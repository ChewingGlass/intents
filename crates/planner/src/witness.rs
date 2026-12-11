//! The witness of each intent output: the intent that the recipe's accounts hold, such as a
//! multisig's stored transaction. The planner resolves and builds it as it does any intent, with
//! its rent payer as both payers, and refuses it unless the output binds its instructions and,
//! when the stored transaction holds checks, the witness as what checks them. `begin_intent`
//! checks the witness again (`programs/registry/src/verify/nested.rs`). A witness's instructions do
//! not run in the plan, so the planner simulates only its builder.
//!
//! A witness of a flow holds each step as a part, and the stored transaction holds the parts'
//! instructions in order (`programs/registry/src/verify/witness_flow.rs`).

use sha2::{Digest as _, Sha256};

use sdp_intents_engine::{
    intent_output, message_form, Chain, CheckedBy, MessageInstruction, Payers, Recipe, Resolution,
};
use sdp_intents_render::{intent_outputs, Column, MessagePart, Name, NestedChecks, Publisher, Values};
use sdp_intents_spec::builder::{CARRIED, DERIVED};
use sdp_intents_spec::wire::DocumentIdV1;
use sdp_intents_spec::{AccountRole, Address, Intent, RecipeKind};

use crate::plan::{organization, Built};
use crate::registry::{fixed_accounts, intent_versions, read_version};
use crate::segment::{Earlier, MAX_BUILDER_SIMULATIONS};
use crate::stated_build::derived_step_versions;
use crate::{Instruction, PlanError, Simulation, SimulationResult, Witness};

/// A witness as `begin_intent` takes it.
#[derive(Clone, Debug)]
pub(crate) struct PlannedWitness {
    /// The witness's header and arguments, as `nested.rs` reads them.
    pub(crate) bytes: Vec<u8>,
    pub(crate) accounts: Vec<Address>,
    pub(crate) program_implementations: Vec<DocumentIdV1>,
    /// The witness's outcome, which the outer message shows in place of its output.
    pub(crate) message: String,
    /// The witness's interface display, which the outer display shows in place of its output.
    pub(crate) display: String,
}

pub(crate) enum WitnessStep {
    Fetch(Vec<Address>),
    Simulate(Simulation),
    Planned(PlannedWitness),
}

pub(crate) struct WitnessPlanner<'a> {
    witness: &'a Witness<'a>,
    expected: [u8; 32],
    /// The witness itself, or each step of a witnessed flow.
    parts: Vec<PartPlan>,
    /// The witness is a flow, whose parts are its steps.
    flow: bool,
    /// The part whose builder runs.
    awaiting: Option<(usize, Address)>,
    /// The builder's result, which `build` reads against the chain. A bound output names an
    /// account of the recipe, so the result needs the resolved recipe.
    answered: Option<Answered>,
    /// The outer message's names, which the witness's message prints.
    names: Vec<Name>,
}

struct Answered {
    position: usize,
    builder: Address,
    result: SimulationResult,
}

/// One intent whose instructions the stored transaction holds, and what its build found so far.
struct PartPlan {
    interface: Vec<u8>,
    implementation: Vec<u8>,
    intent: Vec<u8>,
    /// The version accounts that hold the documents, until they are read.
    versions: Option<[Address; 2]>,
    extra_accounts: Vec<Address>,
    builder_simulations: usize,
    built: Option<Built>,
}

impl PartPlan {
    fn recipe<'p>(&'p self, rent_payer: &'p Address) -> Result<Recipe<'p>, PlanError> {
        let payers = Payers { fee: rent_payer, rent: rent_payer };

        Ok(Recipe::parse(&self.interface, &self.implementation, &self.intent, payers)?)
    }

    /// The recipe with its accounts resolved, once the chain holds every account that it reads.
    fn resolved<'p, C: Chain>(&'p self, rent_payer: &'p Address, chain: &C) -> Result<Recipe<'p>, PlanError> {
        let mut recipe = self.recipe(rent_payer)?;

        match recipe.resolve(chain)? {
            Resolution::Missing(_) => Err(PlanError::Unresolved),
            Resolution::Complete => Ok(recipe),
        }
    }

    /// The part's instructions, as the stored transaction holds them.
    fn stored(&self) -> Result<&[Instruction], PlanError> {
        Ok(&self.built.as_ref().ok_or(PlanError::OutOfOrder)?.instructions)
    }
}

impl<'a> WitnessPlanner<'a> {
    pub(crate) fn new(witness: &'a Witness<'a>, expected: [u8; 32], names: Vec<Name>) -> Result<Self, PlanError> {
        let flow = sdp_intents_spec::Implementation::parse(witness.implementation)?.recipe()? == RecipeKind::Flow;
        let own = PartPlan {
            interface: witness.interface.to_vec(),
            implementation: witness.implementation.to_vec(),
            intent: witness.intent.to_vec(),
            versions: None,
            extra_accounts: Vec::new(),
            builder_simulations: 0,
            built: None,
        };
        let steps = witness.steps.iter().map(|intent| {
            Ok(PartPlan {
                interface: Vec::new(),
                implementation: Vec::new(),
                intent: intent.clone(),
                versions: Some(intent_versions(&Intent::parse(intent)?)?),
                extra_accounts: Vec::new(),
                builder_simulations: 0,
                built: None,
            })
        });

        let parts = match flow {
            true => steps.collect::<Result<Vec<_>, PlanError>>()?,
            false if witness.steps.is_empty() => vec![own],
            false => return Err(PlanError::WitnessRecipe),
        };

        Ok(Self { witness, expected, parts, flow, awaiting: None, answered: None, names })
    }

    pub(crate) fn next<C: Chain>(
        &mut self,
        earlier: &Earlier<'_, C>,
        funder: Address,
        scratch: Address,
    ) -> Result<WitnessStep, PlanError> {
        match self.build(earlier, funder, scratch)? {
            Some(step) => Ok(step),
            None => self.planned(earlier),
        }
    }

    /// The next fetch or builder simulation of a part, or `None` once every part is built.
    pub(crate) fn build<C: Chain>(
        &mut self,
        earlier: &Earlier<'_, C>,
        funder: Address,
        scratch: Address,
    ) -> Result<Option<WitnessStep>, PlanError> {
        if self.awaiting.is_some() {
            return Err(PlanError::OutOfOrder);
        }

        let missing: Vec<Address> = self
            .parts
            .iter()
            .filter_map(|part| part.versions)
            .flatten()
            .filter(|address| earlier.chain.account(address).is_none())
            .collect();

        if !missing.is_empty() {
            return Ok(Some(WitnessStep::Fetch(missing)));
        }

        for part in self.parts.iter_mut() {
            if let Some([interface, implementation]) = part.versions.take() {
                part.interface = read_version(earlier.chain, &interface)?.to_vec();
                part.implementation = read_version(earlier.chain, &implementation)?.to_vec();
            }
        }

        if let Some(answered) = self.answered.take() {
            self.stage(answered, earlier.chain)?;
        }

        match self.parts.iter().position(|part| part.built.is_none()) {
            Some(position) => self.build_part(position, earlier, funder, scratch),
            None => Ok(None),
        }
    }

    pub(crate) fn simulated(&mut self, result: SimulationResult) -> Result<(), PlanError> {
        let (position, builder) = self.awaiting.take().ok_or(PlanError::OutOfOrder)?;
        self.answered = Some(Answered { position, builder, result });

        Ok(())
    }

    fn stage<C: Chain>(&mut self, answered: Answered, chain: &C) -> Result<(), PlanError> {
        let Answered { position, builder, result } = answered;
        let rent_payer = self.witness.rent_payer;
        let part = self.parts.get_mut(position).ok_or(PlanError::OutOfOrder)?;
        let staged = crate::segment::staged(&part.resolved(&rent_payer, chain)?, builder, result)?;

        match staged {
            crate::segment::Staged::Ready(built) => part.built = Some(*built),
            crate::segment::Staged::MoreAccounts(addresses) => part.extra_accounts.extend(addresses),
        }

        Ok(())
    }

    fn build_part<C: Chain>(
        &mut self,
        position: usize,
        earlier: &Earlier<'_, C>,
        funder: Address,
        scratch: Address,
    ) -> Result<Option<WitnessStep>, PlanError> {
        let rent_payer = self.witness.rent_payer;
        let part = self.parts.get_mut(position).ok_or(PlanError::OutOfOrder)?;
        let mut recipe = part.recipe(&rent_payer)?;

        if let Resolution::Missing(missing) = recipe.resolve(earlier.chain)? {
            return Ok(Some(WitnessStep::Fetch(missing.addresses().copied().collect())));
        }

        match recipe.implementation().recipe()? {
            RecipeKind::Static => {
                let built = Built::from_static(&recipe, earlier.chain)?;
                part.built = Some(built);

                self.build(earlier, funder, scratch)
            }
            RecipeKind::Program if part.builder_simulations == MAX_BUILDER_SIMULATIONS => Err(PlanError::TooManyRounds),
            RecipeKind::Program => {
                let call = recipe.builder_call(earlier.chain, &part.extra_accounts)?;
                let builder = *call.program;
                let simulation = Simulation {
                    state: earlier.state.to_vec(),
                    ..Simulation::staged(&call, earlier.instructions, funder, scratch)?
                };
                part.builder_simulations = part.builder_simulations.saturating_add(1);
                self.awaiting = Some((position, builder));

                Ok(Some(WitnessStep::Simulate(simulation)))
            }
            RecipeKind::Remote
            | RecipeKind::RemoteTransaction
            | RecipeKind::Shielded
            | RecipeKind::Flow
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs => Err(PlanError::WitnessRecipe),
        }
    }

    /// Whether the built parts are a witness of the output: its instructions, and either nothing or
    /// the witness as what checks them (`sdp_intents_engine::intent_output`). A part that holds an
    /// intent output or names a signer cannot be a witness.
    pub(crate) fn builds_expected(&self) -> Result<bool, PlanError> {
        Ok(self.checks()?.is_some())
    }

    /// What checks the built parts when they run, as the output binds it, or `None` when the output
    /// binds other instructions.
    fn checks(&self) -> Result<Option<NestedChecks>, PlanError> {
        let rent_payer = self.witness.rent_payer;
        let stored = self.parts.iter().map(PartPlan::stored).collect::<Result<Vec<_>, _>>()?;

        for part in &self.parts {
            let built = part.built.as_ref().ok_or(PlanError::OutOfOrder)?;

            if !intent_outputs(&part.recipe(&rent_payer)?, &built.outputs)?.is_empty() {
                return Err(PlanError::NestedIntent);
            }

            if !built.signers.is_empty() {
                return Err(PlanError::WitnessRecipe);
            }
        }

        let form_hash = message_form_hash(&stored.concat())?;
        let tagged_steps = (0u8..)
            .zip(self.parts.iter().filter(|_| self.flow))
            .map(|(position, part)| tagged_step_intent(self.witness, position, &part.intent))
            .collect::<Result<Vec<_>, _>>()?;
        let steps: Vec<&[u8]> = tagged_steps.iter().map(Vec::as_slice).collect();
        let checked_by = match self.flow {
            false => CheckedBy::Intent(self.witness.intent),
            true => CheckedBy::Flow { intent: self.witness.intent, steps: &steps },
        };
        let output = |checked_by: &CheckedBy<'_>| intent_output(&form_hash, checked_by);

        match (output(&checked_by)? == self.expected, output(&CheckedBy::Nothing)? == self.expected) {
            (true, _) => Ok(Some(NestedChecks::Own)),
            (false, true) => Ok(Some(NestedChecks::Nothing)),
            (false, false) => Ok(None),
        }
    }

    /// Fetches the accounts that the witness's message reads, then compares and encodes it.
    fn planned<C: Chain>(&mut self, earlier: &Earlier<'_, C>) -> Result<WitnessStep, PlanError> {
        let rent_payer = self.witness.rent_payer;
        let chain = earlier.chain;
        let stored = self.parts.iter().map(PartPlan::stored).collect::<Result<Vec<_>, _>>()?;

        let checks = self.checks()?.ok_or(PlanError::WitnessDiffers)?;
        let flow_publisher = self.flow.then(|| self.flow_publisher()).transpose()?;
        let mut message_accounts: Vec<Address> = flow_publisher.into_iter().collect();

        if let Some(missing) = flow_publisher.filter(|publisher| chain.account(publisher).is_none()) {
            return Ok(WitnessStep::Fetch(vec![missing]));
        }

        let mut messages = Vec::new();
        let mut displays = Vec::new();

        for part in &self.parts {
            let recipe = part.resolved(&rent_payer, chain)?;
            let built = part.built.as_ref().ok_or(PlanError::OutOfOrder)?;
            let values = Values { outputs: &built.outputs, names: &self.names, ..Values::new(&recipe, earlier.chain) };
            let accounts = values.message_accounts()?;
            let missing: Vec<Address> =
                accounts.iter().filter(|address| earlier.chain.account(address).is_none()).copied().collect();

            if !missing.is_empty() {
                return Ok(WitnessStep::Fetch(missing));
            }

            let publishers = [publisher(chain, &recipe.implementation().id().publisher)?];
            messages.push(values.nested_part(&publishers, Column::Message, checks)?);
            displays.push(values.render(recipe.interface().display()?, Column::Display)?);
            message_accounts.extend(accounts);
        }

        let message = match self.flow {
            false => messages.iter().map(MessagePart::nested_text).collect(),
            true => sdp_intents_render::flow_text(&self.flow_part(earlier, checks)?, &messages),
        };
        let display = match self.flow {
            false => displays.concat(),
            true => displays.join(", then "),
        };
        let encoded = Encoded::new(self, &stored, &message_accounts, chain)?;
        let program_implementations = self
            .parts
            .iter()
            .map(|part| {
                let implementation = sdp_intents_spec::Implementation::parse_published(&part.implementation)?;

                crate::builder_pins::program_implementation(implementation)
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect();

        Ok(WitnessStep::Planned(PlannedWitness {
            bytes: encoded.bytes(self, chain)?,
            accounts: encoded.accounts,
            program_implementations,
            message,
            display,
        }))
    }

    /// The flow implementation's nested part with the flow's inputs.
    fn flow_part<C: Chain>(&self, earlier: &Earlier<'_, C>, checks: NestedChecks) -> Result<MessagePart, PlanError> {
        let payers = Payers { fee: &self.witness.rent_payer, rent: &self.witness.rent_payer };
        let recipe = Recipe::parse(self.witness.interface, self.witness.implementation, self.witness.intent, payers)?;
        let values = Values { names: &self.names, ..Values::new(&recipe, earlier.chain) };
        let publishers = [publisher(earlier.chain, &recipe.implementation().id().publisher)?];

        Ok(values.nested_part(&publishers, Column::Message, checks)?)
    }

    fn flow_publisher(&self) -> Result<Address, PlanError> {
        Ok(sdp_intents_spec::Implementation::parse(self.witness.implementation)?.id().publisher)
    }
}

/// A witness's accounts and indexed instructions. The accounts after the two indexes and the two
/// versions start with each part's chain: a lone witness's table and a builder's last round, or for
/// each step of a flow, its two indexes and two versions and then its chain. They grow by each
/// address that the instructions or the messages name.
struct Encoded {
    accounts: Vec<Address>,
    chain_len: u8,
    rent_payer: u8,
    instructions: Vec<u8>,
    /// Each part's place in the accounts after the versions: its fixed accounts and its chain.
    places: Vec<PartPlace>,
}

#[derive(Clone, Copy)]
struct PartPlace {
    fixed: u8,
    chain_start: u8,
    chain_len: u8,
}

impl Encoded {
    fn new<C: Chain>(
        planner: &WitnessPlanner<'_>,
        stored: &[&[Instruction]],
        message_accounts: &[Address],
        chain: &C,
    ) -> Result<Self, PlanError> {
        let rent_payer = planner.witness.rent_payer;
        let mut addresses = Vec::new();
        let mut places = Vec::new();

        for part in &planner.parts {
            let recipe = part.resolved(&rent_payer, chain)?;
            let fixed = match planner.flow {
                true => fixed_accounts(&recipe)?.to_vec(),
                false => Vec::new(),
            };
            let table_len = recipe.implementation().accounts()?.len();
            let table = (0u8..)
                .take(table_len)
                .map(|account| recipe.address(account).copied().ok_or(PlanError::Unresolved))
                .collect::<Result<Vec<_>, _>>()?;
            let chain: Vec<Address> = table.into_iter().chain(part.extra_accounts.iter().copied()).collect();
            let byte = |position: usize| u8::try_from(position).map_err(|_| too_many(position));

            places.push(PartPlace {
                fixed: byte(addresses.len())?,
                chain_start: byte(addresses.len().saturating_add(fixed.len()))?,
                chain_len: byte(chain.len())?,
            });
            addresses.extend(fixed);
            addresses.extend(chain);
        }

        let chain_len = match planner.flow {
            true => 0,
            false => places.first().map_or(0, |place| place.chain_len),
        };
        let stored: Vec<&Instruction> = stored.iter().flat_map(|part| part.iter()).collect();
        let mut indexed = IndexedInstructionsWriter::new(addresses, stored.iter().copied())?;
        message_accounts.iter().try_for_each(|address| indexed.index(*address).map(drop))?;
        let rent_payer = indexed.index(rent_payer)?;

        let own = planner.witness;
        let payers = Payers { fee: &own.rent_payer, rent: &own.rent_payer };
        let fixed = fixed_accounts(&Recipe::parse(own.interface, own.implementation, own.intent, payers)?)?;
        let accounts: Vec<Address> = fixed.into_iter().chain(indexed.addresses).collect();

        if accounts.len() > usize::from(u8::MAX) {
            return Err(too_many(accounts.len()));
        }

        Ok(Self { accounts, chain_len, rent_payer, instructions: indexed.bytes, places })
    }

    /// The account count, `chain_len`, and `rent_payer`, then the intent, the outputs, the bumps, the
    /// builder's bumps, the instructions, and a flow's steps. A lone witness's part fills the fields,
    /// and a flow's fields are empty but for its intent.
    fn bytes<C: Chain>(&self, planner: &WitnessPlanner<'_>, chain: &C) -> Result<Vec<u8>, PlanError> {
        let rent_payer = planner.witness.rent_payer;
        let parts = planner
            .parts
            .iter()
            .map(|part| {
                let built = part.built.as_ref().ok_or(PlanError::OutOfOrder)?;
                let bumps = part.resolved(&rent_payer, chain)?.bumps()?.as_slice().to_vec();

                Ok([part.intent.clone(), built.outputs.clone(), bumps, built.builder_bumps.clone()])
            })
            .collect::<Result<Vec<_>, PlanError>>()?;
        let empty = Vec::new();
        let (own, steps) = match planner.flow {
            false => {
                let [intent, outputs, bumps, builder_bumps] = parts.first().ok_or(PlanError::OutOfOrder)?;

                ([intent, outputs, bumps, builder_bumps], Vec::new())
            }
            true => {
                let steps = parts
                    .iter()
                    .zip(&self.places)
                    .zip(&planner.parts)
                    .zip(0u8..)
                    .map(|(((vecs, place), part), position)| {
                        let count = part.stored()?.len();
                        let header = [
                            place.fixed,
                            place.chain_start,
                            place.chain_len,
                            u8::try_from(count).map_err(|_| too_many(count))?,
                        ];
                        let [intent, outputs, bumps, builder_bumps] = vecs;
                        let intent = tagged_step_intent(planner.witness, position, intent)?;

                        step_bytes(header, [&intent, outputs, bumps, builder_bumps])
                    })
                    .collect::<Result<Vec<_>, PlanError>>()?;

                ([&planner.witness.intent.to_vec(), &empty, &empty, &empty], steps)
            }
        };
        let accounts_len = u8::try_from(self.accounts.len()).map_err(|_| too_many(self.accounts.len()))?;
        let [intent, outputs, bumps, builder_bumps] = own;
        let header = [accounts_len, self.chain_len, self.rent_payer];

        witness_bytes(header, [intent, outputs, bumps, builder_bumps, &self.instructions], &steps)
    }
}

/// The registry's `WitnessArgsV1`: the header, five `Vec<u8>`, then the steps as a `Vec`.
fn witness_bytes(header: [u8; 3], fields: [&[u8]; 5], steps: &[Vec<u8>]) -> Result<Vec<u8>, PlanError> {
    let fields = fields.iter().map(|field| prefixed(field)).collect::<Result<Vec<_>, _>>()?;

    Ok([header.to_vec(), fields.concat(), borsh_len(steps.len())?.to_vec(), steps.concat()].concat())
}

/// The registry's `StepArgsV1`: the header, then four `Vec<u8>`.
fn step_bytes(header: [u8; 4], fields: [&[u8]; 4]) -> Result<Vec<u8>, PlanError> {
    let fields = fields.iter().map(|field| prefixed(field)).collect::<Result<Vec<_>, _>>()?;

    Ok([header.to_vec(), fields.concat()].concat())
}

/// `bytes` behind a `u32` length.
fn prefixed(bytes: &[u8]) -> Result<Vec<u8>, PlanError> {
    Ok([&borsh_len(bytes.len())?[..], bytes].concat())
}

/// The `u32` length that starts a borsh `Vec`.
pub(crate) fn borsh_len(len: usize) -> Result<[u8; 4], PlanError> {
    Ok(u32::try_from(len).map_err(|_| PlanError::too_long(len))?.to_le_bytes())
}

/// `IndexedInstructions` (`sdp_intents_spec::builder`) over `addresses`, which grows by each
/// address that it does not hold.
pub struct IndexedInstructionsWriter {
    pub addresses: Vec<Address>,
    pub bytes: Vec<u8>,
}

impl IndexedInstructionsWriter {
    /// The count of `instructions`, then each instruction.
    pub fn new<'i>(
        addresses: Vec<Address>,
        instructions: impl ExactSizeIterator<Item = &'i Instruction>,
    ) -> Result<Self, PlanError> {
        let count = u8::try_from(instructions.len()).map_err(|_| too_many(instructions.len()))?;
        let mut writer = Self { addresses, bytes: vec![count] };
        instructions.into_iter().try_for_each(|instruction| writer.push(instruction))?;

        Ok(writer)
    }

    /// The index of `address`, which it appends when `addresses` does not hold it.
    pub fn index(&mut self, address: Address) -> Result<u8, PlanError> {
        let position = match self.addresses.iter().position(|known| *known == address) {
            Some(position) => position,
            None => {
                self.addresses.push(address);
                self.addresses.len().saturating_sub(1)
            }
        };

        u8::try_from(position).map_err(|_| too_many(position))
    }

    fn push(&mut self, instruction: &Instruction) -> Result<(), PlanError> {
        let program = self.index(instruction.program)?;
        let num_accounts =
            u8::try_from(instruction.accounts.len()).map_err(|_| too_many(instruction.accounts.len()))?;
        let data_len = u16::try_from(instruction.data.len()).map_err(|_| too_many(instruction.data.len()))?;
        self.bytes.extend_from_slice(&[program, num_accounts]);
        self.bytes.extend_from_slice(&data_len.to_le_bytes());

        for meta in &instruction.accounts {
            let index = self.index(meta.address)?;
            self.bytes.extend_from_slice(&[index, u8::from(meta.role)]);
        }

        self.bytes.extend_from_slice(&instruction.data);

        Ok(())
    }
}

fn too_many(used: usize) -> PlanError {
    PlanError::DoesNotFit { limit: crate::Limit::Accounts, used, max: usize::from(u8::MAX) }
}

impl MessageInstruction for Instruction {
    fn program(&self) -> Address {
        self.program
    }

    fn account_count(&self) -> usize {
        self.accounts.len()
    }

    fn account(&self, index: usize) -> Option<(Address, AccountRole)> {
        self.accounts.get(index).map(|meta| (meta.address, meta.role))
    }

    fn data(&self) -> &[u8] {
        &self.data
    }
}

/// The publisher at `address`, with the name that its organization account holds.
pub(crate) fn publisher<C: Chain>(chain: &C, address: &Address) -> Result<Publisher, PlanError> {
    Ok(Publisher { address: *address, name: organization(chain, address)? })
}

pub(crate) fn message_form_hash(instructions: &[Instruction]) -> Result<[u8; 32], PlanError> {
    let mut hasher = Sha256::new();
    message_form(instructions, |piece| hasher.update(piece))?;

    Ok(hasher.finalize().into())
}

/// A step's intent as a witnessed flow holds it: its exact versions when it derives from the flow,
/// or else the whole intent (`sdp_intents_spec::builder::StepIntent::read_tagged`).
fn tagged_step_intent(flow: &Witness<'_>, position: u8, intent: &[u8]) -> Result<Vec<u8>, PlanError> {
    match derived_step_versions(flow.implementation, flow.intent, position, intent)? {
        Some(versions) => Ok([&[DERIVED][..], &versions.to_bytes()].concat()),
        None => Ok([&[CARRIED][..], intent].concat()),
    }
}

/// A witness as `begin_intent` holds it, before its accounts are sliced.
pub(crate) struct DecodedWitness<'d> {
    pub(crate) accounts_len: usize,
    pub(crate) rent_payer: usize,
    pub(crate) intent: &'d [u8],
    pub(crate) outputs: &'d [u8],
    /// The stored instructions, indexed into the accounts after the two indexes and two versions.
    pub(crate) instructions: &'d [u8],
    /// A witnessed flow's steps (`programs/registry/src/verify/witness_flow.rs`), or none.
    pub(crate) steps: Vec<DecodedStep<'d>>,
}

/// One step of a witnessed flow, as `begin_intent` holds it.
pub(crate) struct DecodedStep<'d> {
    /// The position of the step's two indexes and two versions in the accounts after the versions.
    pub(crate) fixed: usize,
    pub(crate) intent: &'d [u8],
    pub(crate) outputs: &'d [u8],
}

/// `begin_intent`'s nested intents: each witness, then how many stated intents' indexes end the
/// accounts, and the stated intent's build as a borsh `Vec<u8>`.
pub(crate) struct DecodedNested<'d> {
    pub(crate) witnesses: Vec<DecodedWitness<'d>>,
    pub(crate) stated_intents: usize,
    pub(crate) stated_build: Option<&'d [u8]>,
}

impl DecodedNested<'_> {
    /// Each stated intent's interface index and implementation index.
    pub(crate) fn stated_accounts(&self) -> usize {
        self.stated_intents.saturating_mul(2)
    }
}

/// Reads the registry's `NestedArgsV1`: the witnesses, then the stated intents as an option of
/// their count and the stated intent's build. Empty `nested` holds neither.
pub(crate) fn decode_witnesses(nested: &[u8]) -> Option<DecodedNested<'_>> {
    if nested.is_empty() {
        return Some(DecodedNested { witnesses: Vec::new(), stated_intents: 0, stated_build: None });
    }

    let mut rest = nested;
    let witnesses = (0..take_len(&mut rest)?).map(|_| decode_witness(&mut rest)).collect::<Option<Vec<_>>>()?;

    match rest {
        [0] => Some(DecodedNested { witnesses, stated_intents: 0, stated_build: None }),
        [1, stated_intents, build @ ..] if *stated_intents > 0 => {
            let mut tail = build;
            take_vec(&mut tail)?;

            tail.is_empty().then_some(DecodedNested {
                witnesses,
                stated_intents: usize::from(*stated_intents),
                stated_build: Some(build),
            })
        }
        _ => None,
    }
}

/// The header, five `Vec<u8>` and the steps of one witness.
fn decode_witness<'d>(rest: &mut &'d [u8]) -> Option<DecodedWitness<'d>> {
    let ([accounts_len, _chain_len, rent_payer], tail) =
        rest.split_first_chunk::<3>().map(|(header, tail)| (*header, tail))?;
    *rest = tail;
    let intent = take_vec(rest)?;
    let outputs = take_vec(rest)?;
    (0..2).try_for_each(|_| take_vec(rest).map(drop))?;
    let instructions = take_vec(rest)?;
    let steps = (0..take_len(rest)?).map(|_| decode_step(rest)).collect::<Option<Vec<_>>>()?;

    Some(DecodedWitness {
        accounts_len: usize::from(accounts_len),
        rent_payer: usize::from(rent_payer),
        intent,
        outputs,
        instructions,
        steps,
    })
}

/// The header and four `Vec<u8>` of one step.
fn decode_step<'d>(rest: &mut &'d [u8]) -> Option<DecodedStep<'d>> {
    let ([fixed, _chain_start, _chain_len, _instructions], tail) =
        rest.split_first_chunk::<4>().map(|(header, tail)| (*header, tail))?;
    *rest = tail;
    let intent = take_vec(rest)?;
    let outputs = take_vec(rest)?;
    (0..2).try_for_each(|_| take_vec(rest).map(drop))?;

    Some(DecodedStep { fixed: usize::from(fixed), intent, outputs })
}

/// The `u32` length of a borsh `Vec` from the front of `rest`.
fn take_len(rest: &mut &[u8]) -> Option<u32> {
    let (len, tail) = rest.split_first_chunk::<4>()?;
    *rest = tail;

    Some(u32::from_le_bytes(*len))
}

/// A borsh `Vec<u8>` from the front of `rest`.
fn take_vec<'d>(rest: &mut &'d [u8]) -> Option<&'d [u8]> {
    let len = usize::try_from(take_len(rest)?).ok()?;
    let (bytes, tail) = rest.split_at_checked(len)?;
    *rest = tail;

    Some(bytes)
}

#[cfg(test)]
mod tests {
    use sdp_intents_spec::verify_args::{VerifyArgsView, DISCRIMINATOR_LEN, SEGMENT_LAYOUT_LEN};

    use super::*;

    fn planned(bytes: Vec<u8>) -> PlannedWitness {
        PlannedWitness {
            bytes,
            accounts: Vec::new(),
            program_implementations: Vec::new(),
            message: String::new(),
            display: String::new(),
        }
    }

    /// `begin_intent`'s data with `nested` and every other argument empty.
    fn verify_data(nested: &[u8]) -> Vec<u8> {
        let empty = [0u8; 4];
        let fields = [&[0; DISCRIMINATOR_LEN][..], &empty, &empty, &empty, &empty, &empty, &[0; SEGMENT_LAYOUT_LEN]];

        [&fields.concat()[..], &empty, &prefixed(nested).unwrap()].concat()
    }

    /// What the planner writes, the planner's verifier and `VerifyArgsView` read back. The registry
    /// reads the same bytes as `NestedArgsV1` (`programs/registry/src/verify/nested.rs`).
    #[test]
    fn written_witnesses_read_back() {
        let step = |fixed, intent: &[u8]| step_bytes([fixed, 4, 2, 1], [intent, b"out", b"", b""]).unwrap();
        let flow = witness_bytes([9, 0, 3], [b"flow", b"", b"", b"", b"ix"], &[step(0, b"one"), step(4, b"two")]);
        let lone = witness_bytes([5, 2, 1], [b"lone", b"o", b"b", b"bb", b"ix"], &[]);
        let build = prefixed(b"build").unwrap();
        let witnesses = [planned(flow.unwrap()), planned(lone.unwrap())];
        let nested = crate::registry::nested(&witnesses, 3, &build).unwrap();

        let decoded = decode_witnesses(&nested).unwrap();
        let read: Vec<_> = decoded
            .witnesses
            .iter()
            .map(|witness| (witness.accounts_len, witness.rent_payer, witness.intent))
            .collect();
        assert_eq!(read, [(9, 3, &b"flow"[..]), (5, 1, &b"lone"[..])]);
        let steps: Vec<_> = decoded.witnesses[0].steps.iter().map(|step| (step.fixed, step.intent)).collect();
        assert_eq!(steps, [(0, &b"one"[..]), (4, &b"two"[..])]);
        assert!(decoded.witnesses[1].steps.is_empty());
        assert_eq!((decoded.stated_intents, decoded.stated_build), (3, Some(build.as_slice())));

        let data = verify_data(&nested);
        assert_eq!(VerifyArgsView::parse(&data).unwrap().witness_accounts(), Ok(9 + 5 + 6));
        assert!(decode_witnesses(&[nested.as_slice(), &[0]].concat()).is_none());
    }

    #[test]
    fn no_witness_and_no_stated_intent_write_nothing() {
        let nested = crate::registry::nested(&[], 0, b"ignored").unwrap();
        assert!(nested.is_empty());
        assert!(decode_witnesses(&nested).unwrap().witnesses.is_empty());

        let lone = witness_bytes([5, 0, 0], [b"lone", b"", b"", b"", b""], &[]).unwrap();
        let nested = crate::registry::nested(&[planned(lone)], 0, b"ignored").unwrap();
        assert_eq!(nested.last(), Some(&0));
        assert_eq!(decode_witnesses(&nested).unwrap().stated_build, None);
        assert_eq!(VerifyArgsView::parse(&verify_data(&nested)).unwrap().witness_accounts(), Ok(5));
    }
}
