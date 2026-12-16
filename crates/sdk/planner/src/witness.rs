//! The witness of each intent output: the intent that the recipe's accounts hold, such as a
//! multisig's stored transaction. The planner resolves and builds it as it does any intent, with
//! its rent payer as both payers, and refuses it unless the output binds its instructions and,
//! when the stored transaction holds checks, the witness as what checks them. `begin_intent`
//! checks the witness again (`programs/core/registry/src/verify/nested.rs`). A witness's instructions do
//! not run in the plan, so the planner simulates only its builder.

use sha2::{Digest as _, Sha256};

use intents_engine::{intent_output, message_form, Chain, CheckedBy, MessageInstruction, Payers, Recipe, Resolution};
use intents_render::{intent_outputs, Column, Name, NestedChecks, Publisher, Values};
use intents_spec::wire::DocumentIdV1;
use intents_spec::{AccountRole, Address, RecipeKind};

use crate::plan::{organization, Built};
use crate::registry::fixed_accounts;
use crate::segment::{Earlier, MAX_BUILDER_SIMULATIONS};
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
    part: PartPlan,
    /// The builder that runs.
    awaiting: Option<Address>,
    /// The builder's result, which `build` reads against the chain. A bound output names an
    /// account of the recipe, so the result needs the resolved recipe.
    answered: Option<Answered>,
    /// The outer message's names, which the witness's message prints.
    names: Vec<Name>,
}

struct Answered {
    builder: Address,
    result: SimulationResult,
}

/// The intent whose instructions the stored transaction holds, and what its build found so far.
struct PartPlan {
    interface: Vec<u8>,
    implementation: Vec<u8>,
    intent: Vec<u8>,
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
        let part = PartPlan {
            interface: witness.interface.to_vec(),
            implementation: witness.implementation.to_vec(),
            intent: witness.intent.to_vec(),
            extra_accounts: Vec::new(),
            builder_simulations: 0,
            built: None,
        };

        Ok(Self { witness, expected, part, awaiting: None, answered: None, names })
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

    /// The next fetch or builder simulation, or `None` once the witness is built.
    pub(crate) fn build<C: Chain>(
        &mut self,
        earlier: &Earlier<'_, C>,
        funder: Address,
        scratch: Address,
    ) -> Result<Option<WitnessStep>, PlanError> {
        if self.awaiting.is_some() {
            return Err(PlanError::OutOfOrder);
        }

        if let Some(answered) = self.answered.take() {
            self.stage(answered, earlier.chain)?;
        }

        match self.part.built {
            None => self.build_part(earlier, funder, scratch),
            Some(_) => Ok(None),
        }
    }

    pub(crate) fn simulated(&mut self, result: SimulationResult) -> Result<(), PlanError> {
        let builder = self.awaiting.take().ok_or(PlanError::OutOfOrder)?;
        self.answered = Some(Answered { builder, result });

        Ok(())
    }

    fn stage<C: Chain>(&mut self, answered: Answered, chain: &C) -> Result<(), PlanError> {
        let Answered { builder, result } = answered;
        let rent_payer = self.witness.rent_payer;
        let part = &mut self.part;
        let staged = crate::segment::staged(&part.resolved(&rent_payer, chain)?, builder, result)?;

        match staged {
            crate::segment::Staged::Ready(built) => part.built = Some(*built),
            crate::segment::Staged::MoreAccounts(addresses) => part.extra_accounts.extend(addresses),
        }

        Ok(())
    }

    fn build_part<C: Chain>(
        &mut self,
        earlier: &Earlier<'_, C>,
        funder: Address,
        scratch: Address,
    ) -> Result<Option<WitnessStep>, PlanError> {
        let rent_payer = self.witness.rent_payer;
        let part = &mut self.part;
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
                self.awaiting = Some(builder);

                Ok(Some(WitnessStep::Simulate(simulation)))
            }
            RecipeKind::Remote
            | RecipeKind::RemoteTransaction
            | RecipeKind::Shielded
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs => Err(PlanError::WitnessRecipe),
        }
    }

    /// Whether the built witness is a witness of the output: its instructions, and either nothing or
    /// the witness as what checks them (`intents_engine::intent_output`). A witness that holds an
    /// intent output or names a signer cannot be one.
    pub(crate) fn builds_expected(&self) -> Result<bool, PlanError> {
        Ok(self.checks()?.is_some())
    }

    /// What checks the built instructions when they run, as the output binds it, or `None` when the
    /// output binds other instructions.
    fn checks(&self) -> Result<Option<NestedChecks>, PlanError> {
        let rent_payer = self.witness.rent_payer;
        let part = &self.part;
        let built = part.built.as_ref().ok_or(PlanError::OutOfOrder)?;

        if !intent_outputs(&part.recipe(&rent_payer)?, &built.outputs)?.is_empty() {
            return Err(PlanError::NestedIntent);
        }

        if !built.signers.is_empty() {
            return Err(PlanError::WitnessRecipe);
        }

        let form_hash = message_form_hash(part.stored()?)?;
        let checked_by = CheckedBy::Intent(self.witness.intent);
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
        let part = &self.part;

        let checks = self.checks()?.ok_or(PlanError::WitnessDiffers)?;
        let recipe = part.resolved(&rent_payer, chain)?;
        let built = part.built.as_ref().ok_or(PlanError::OutOfOrder)?;
        let values = Values { outputs: &built.outputs, names: &self.names, ..Values::new(&recipe, chain) };
        let message_accounts = values.message_accounts()?;
        let missing: Vec<Address> =
            message_accounts.iter().filter(|address| chain.account(address).is_none()).copied().collect();

        if !missing.is_empty() {
            return Ok(WitnessStep::Fetch(missing));
        }

        let publishers = [publisher(chain, &recipe.implementation().id().publisher)?];
        let message = values.nested_part(&publishers, Column::Message, checks)?.nested_text();
        let display = values.render(recipe.interface().display()?, Column::Display)?;
        let encoded = Encoded::new(self, &message_accounts, chain)?;
        let implementation = intents_spec::Implementation::parse_published(&part.implementation)?;
        let program_implementations =
            crate::builder_pins::program_implementation(implementation)?.into_iter().collect();

        Ok(WitnessStep::Planned(PlannedWitness {
            bytes: encoded.bytes(self, chain)?,
            accounts: encoded.accounts,
            program_implementations,
            message,
            display,
        }))
    }
}

/// A witness's accounts and indexed instructions. The accounts after the two indexes and the two
/// versions start with its chain: its table and a builder's last round. They grow by each address
/// that the instructions or the message name.
struct Encoded {
    accounts: Vec<Address>,
    chain_len: u8,
    rent_payer: u8,
    instructions: Vec<u8>,
}

impl Encoded {
    fn new<C: Chain>(planner: &WitnessPlanner<'_>, message_accounts: &[Address], chain: &C) -> Result<Self, PlanError> {
        let rent_payer = planner.witness.rent_payer;
        let part = &planner.part;
        let recipe = part.resolved(&rent_payer, chain)?;
        let table_len = recipe.implementation().accounts()?.len();
        let table = (0u8..)
            .take(table_len)
            .map(|account| recipe.address(intents_spec::Index::new(account)).copied().ok_or(PlanError::Unresolved))
            .collect::<Result<Vec<_>, _>>()?;
        let addresses: Vec<Address> = table.into_iter().chain(part.extra_accounts.iter().copied()).collect();
        let chain_len = u8::try_from(addresses.len()).map_err(|_| too_many(addresses.len()))?;
        let mut indexed = IndexedInstructionsWriter::new(addresses, part.stored()?.iter())?;
        message_accounts.iter().try_for_each(|address| indexed.index(*address).map(drop))?;
        let rent_payer = indexed.index(rent_payer)?;

        let own = planner.witness;
        let payers = Payers { fee: &own.rent_payer, rent: &own.rent_payer };
        let fixed = fixed_accounts(&Recipe::parse(own.interface, own.implementation, own.intent, payers)?)?;
        let accounts: Vec<Address> = fixed.into_iter().chain(indexed.addresses).collect();

        if accounts.len() > usize::from(u8::MAX) {
            return Err(too_many(accounts.len()));
        }

        Ok(Self { accounts, chain_len, rent_payer, instructions: indexed.bytes })
    }

    /// The account count, `chain_len`, and `rent_payer`, then the intent, the outputs, the bumps, the
    /// builder's bumps and the instructions.
    fn bytes<C: Chain>(&self, planner: &WitnessPlanner<'_>, chain: &C) -> Result<Vec<u8>, PlanError> {
        let part = &planner.part;
        let built = part.built.as_ref().ok_or(PlanError::OutOfOrder)?;
        let bumps = part.resolved(&planner.witness.rent_payer, chain)?.bumps()?.as_slice().to_vec();
        let accounts_len = u8::try_from(self.accounts.len()).map_err(|_| too_many(self.accounts.len()))?;
        let header = [accounts_len, self.chain_len, self.rent_payer];

        witness_bytes(header, [&part.intent, &built.outputs, &bumps, &built.builder_bumps, &self.instructions])
    }
}

/// The registry's `WitnessArgsV1`: the header, then five `Vec<u8>`.
fn witness_bytes(header: [u8; 3], fields: [&[u8]; 5]) -> Result<Vec<u8>, PlanError> {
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

/// `IndexedInstructions` (`intents_spec::builder`) over `addresses`, which grows by each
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

/// A witness as `begin_intent` holds it, before its accounts are sliced.
pub(crate) struct DecodedWitness<'d> {
    pub(crate) accounts_len: usize,
    pub(crate) rent_payer: usize,
    pub(crate) intent: &'d [u8],
    pub(crate) outputs: &'d [u8],
    /// The stored instructions, indexed into the accounts after the two indexes and two versions.
    pub(crate) instructions: &'d [u8],
}

/// `begin_intent`'s nested intents: each witness, then the stated intent's build as a borsh
/// `Vec<u8>`, whose two indexes end the accounts.
pub(crate) struct DecodedNested<'d> {
    pub(crate) witnesses: Vec<DecodedWitness<'d>>,
    pub(crate) stated_build: Option<&'d [u8]>,
}

impl DecodedNested<'_> {
    /// The stated intent's interface index and implementation index.
    pub(crate) fn stated_accounts(&self) -> usize {
        match self.stated_build {
            None => 0,
            Some(_) => 2,
        }
    }
}

/// Reads the registry's `NestedArgsV1`: the witnesses, then an option of the stated intent's
/// build. Empty `nested` holds neither.
pub(crate) fn decode_witnesses(nested: &[u8]) -> Option<DecodedNested<'_>> {
    if nested.is_empty() {
        return Some(DecodedNested { witnesses: Vec::new(), stated_build: None });
    }

    let mut rest = nested;
    let witnesses = (0..take_len(&mut rest)?).map(|_| decode_witness(&mut rest)).collect::<Option<Vec<_>>>()?;

    match rest {
        [0] => Some(DecodedNested { witnesses, stated_build: None }),
        [1, build @ ..] => {
            let mut tail = build;
            take_vec(&mut tail)?;

            tail.is_empty().then_some(DecodedNested { witnesses, stated_build: Some(build) })
        }
        _ => None,
    }
}

/// The header and five `Vec<u8>` of one witness.
fn decode_witness<'d>(rest: &mut &'d [u8]) -> Option<DecodedWitness<'d>> {
    let ([accounts_len, _chain_len, rent_payer], tail) =
        rest.split_first_chunk::<3>().map(|(header, tail)| (*header, tail))?;
    *rest = tail;
    let intent = take_vec(rest)?;
    let outputs = take_vec(rest)?;
    (0..2).try_for_each(|_| take_vec(rest).map(drop))?;
    let instructions = take_vec(rest)?;

    Some(DecodedWitness {
        accounts_len: usize::from(accounts_len),
        rent_payer: usize::from(rent_payer),
        intent,
        outputs,
        instructions,
    })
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
    use intents_spec::invocation::verify_args::{VerifyArgsView, DISCRIMINATOR_LEN, SEGMENT_LAYOUT_LEN};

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

        [&fields.concat()[..], &prefixed(nested).unwrap()].concat()
    }

    /// What the planner writes, the planner's verifier and `VerifyArgsView` read back. The registry
    /// reads the same bytes as `NestedArgsV1` (`programs/core/registry/src/verify/nested.rs`).
    #[test]
    fn written_witnesses_read_back() {
        let first = witness_bytes([9, 0, 3], [b"first", b"", b"", b"", b"ix"]);
        let lone = witness_bytes([5, 2, 1], [b"lone", b"o", b"b", b"bb", b"ix"]);
        let build = prefixed(b"build").unwrap();
        let witnesses = [planned(first.unwrap()), planned(lone.unwrap())];
        let nested = crate::registry::nested(&witnesses, true, &build).unwrap();

        let decoded = decode_witnesses(&nested).unwrap();
        let read: Vec<_> = decoded
            .witnesses
            .iter()
            .map(|witness| (witness.accounts_len, witness.rent_payer, witness.intent))
            .collect();
        assert_eq!(read, [(9, 3, &b"first"[..]), (5, 1, &b"lone"[..])]);
        assert_eq!(decoded.stated_build, Some(build.as_slice()));

        let data = verify_data(&nested);
        assert_eq!(VerifyArgsView::parse(&data).unwrap().witness_accounts(), Ok(9 + 5 + 2));
        assert!(decode_witnesses(&[nested.as_slice(), &[0]].concat()).is_none());
    }

    #[test]
    fn no_witness_and_no_stated_intent_write_nothing() {
        let nested = crate::registry::nested(&[], false, b"ignored").unwrap();
        assert!(nested.is_empty());
        assert!(decode_witnesses(&nested).unwrap().witnesses.is_empty());

        let lone = witness_bytes([5, 0, 0], [b"lone", b"", b"", b"", b""]).unwrap();
        let nested = crate::registry::nested(&[planned(lone)], false, b"ignored").unwrap();
        assert_eq!(nested.last(), Some(&0));
        assert_eq!(decode_witnesses(&nested).unwrap().stated_build, None);
        assert_eq!(VerifyArgsView::parse(&verify_data(&nested)).unwrap().witness_accounts(), Ok(5));
    }
}
