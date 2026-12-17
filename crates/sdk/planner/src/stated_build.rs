//! The build of a stated intent, which the recipe's builder names as `{builder.intent}`
//! (`intents_spec::builder::StatedBuild`). A builder under CPI returns only a hash, so the planner
//! simulates the stated intent's builder at the top level, over its `MoreAccounts` rounds, and passes
//! its result. The recipe's builder checks it against the stated intent's builder by CPI
//! (`intents_builder::stated`). A static recipe's build holds only its outputs.

use intents_engine::{Chain, Recipe, Resolution};
use intents_spec::builder::{write_instruction, AccountMetaV1, INLINE, PAYER_RENT_PLACEHOLDER};
use intents_spec::{Address, Intent, RecipeKind};

use crate::plan::Built;
use crate::registry::{intent_versions, read_version};
use crate::segment::{Earlier, MAX_BUILDER_ROUNDS};
use crate::simulation::{state_signing_accounts, BuilderAnswer, BuilderResult, StagedCall};
use crate::{Instruction, PlanError, Simulation, SimulationResult};

pub(crate) enum StatedBuildStep {
    Fetch(Vec<Address>),
    Simulate(Simulation),
    /// The build as a borsh `Vec<u8>`.
    Built(Vec<u8>),
}

pub(crate) struct StatedBuildPlanner {
    unit: Unit,
    /// The account that the outer recipe names to pay for the stated intent, or the default address.
    stated_payer: Address,
    builder_simulations: usize,
    awaiting: Option<StagedCall>,
}

/// The stated intent, and what its build found so far.
struct Unit {
    intent: Vec<u8>,
    versions: [Address; 2],
    documents: Option<[Vec<u8>; 2]>,
    extra_accounts: Vec<Address>,
    /// The addresses that the build's compact section names by index: the builder call's accounts,
    /// the rent payer, then the implementation's addresses (`intents_spec::builder::CompactSection`).
    references: Vec<Address>,
    build: Option<Vec<u8>>,
}

impl Unit {
    fn new(intent: &[u8]) -> Result<Self, PlanError> {
        Ok(Self {
            intent: intent.to_vec(),
            versions: intent_versions(&Intent::parse(intent)?)?,
            documents: None,
            extra_accounts: Vec::new(),
            references: Vec::new(),
            build: None,
        })
    }
}

impl StatedBuildPlanner {
    /// `None` when the recipe states no intent.
    pub(crate) fn new(recipe: &Recipe<'_>) -> Result<Option<Self>, PlanError> {
        let Some(stated) = recipe.stated_intent()? else { return Ok(None) };

        let stated_payer = recipe.stated_payer()?.copied().unwrap_or_default();

        Ok(Some(Self { unit: Unit::new(stated.document)?, stated_payer, builder_simulations: 0, awaiting: None }))
    }

    pub(crate) fn next<C: Chain>(
        &mut self,
        earlier: &Earlier<'_, C>,
        funder: Address,
        scratch: Address,
    ) -> Result<StatedBuildStep, PlanError> {
        if self.awaiting.is_some() {
            return Err(PlanError::OutOfOrder);
        }

        if self.unit.documents.is_none() {
            let missing: Vec<Address> =
                self.unit.versions.into_iter().filter(|address| earlier.chain.account(address).is_none()).collect();

            if !missing.is_empty() {
                return Ok(StatedBuildStep::Fetch(missing));
            }

            self.unit.documents = Some(documents_in(earlier.chain, &self.unit.versions)?);
        }

        match &self.unit.build {
            None => self.build_unit(earlier, funder, scratch),
            Some(build) => listed(build, 1).map(StatedBuildStep::Built),
        }
    }

    /// Takes the builder's result. `next` then returns the build, or the next simulation.
    pub(crate) fn simulated(&mut self, result: SimulationResult) -> Result<(), PlanError> {
        let call = self.awaiting.take().ok_or(PlanError::OutOfOrder)?;
        let unit = &mut self.unit;

        let answer = BuilderAnswer::read(call, result)?;

        match answer.result()? {
            BuilderResult::Built(built) => {
                let section = compact_section(&section_bytes(&built.instructions)?, &unit.references)?;
                unit.build = Some(build_bytes(&section, &built.stated, &unit.extra_accounts, &built.outputs)?);
                self.builder_simulations = 0;

                Ok(())
            }
            BuilderResult::MoreAccounts(addresses) => {
                unit.extra_accounts.extend_from_slice(addresses);

                Ok(())
            }
        }
    }

    /// A static recipe builds here. A program recipe's builder runs in a simulation.
    fn build_unit<C: Chain>(
        &mut self,
        earlier: &Earlier<'_, C>,
        funder: Address,
        scratch: Address,
    ) -> Result<StatedBuildStep, PlanError> {
        let unit = &mut self.unit;
        let [interface, implementation] = unit.documents.as_ref().ok_or(PlanError::OutOfOrder)?;
        let mut recipe = Recipe::parse_stated(interface, implementation, &unit.intent, &self.stated_payer)?;

        if let Resolution::Missing(missing) = recipe.resolve(earlier.chain)? {
            return Ok(StatedBuildStep::Fetch(missing.addresses().copied().collect()));
        }

        match recipe.implementation().recipe()? {
            RecipeKind::Static => {
                let built = Built::from_static(&recipe, earlier.chain)?;
                unit.build = Some(build_bytes(&[], &[], &[], &built.outputs)?);

                self.next(earlier, funder, scratch)
            }
            RecipeKind::Program if self.builder_simulations == MAX_BUILDER_ROUNDS => Err(PlanError::TooManyRounds),
            RecipeKind::Program => {
                let signing = state_signing_accounts(&mut recipe, earlier.chain, &unit.extra_accounts, &[])?;
                let call = recipe.builder_call(earlier.chain, &unit.extra_accounts)?;
                let simulation = Simulation {
                    state: earlier.state.to_vec(),
                    ..Simulation::staged(&call, &signing, earlier.instructions, funder, scratch)?
                };
                self.builder_simulations = self.builder_simulations.saturating_add(1);
                self.awaiting = Some(simulation.staged_call()?);
                unit.references = references(&recipe, call.accounts())?;

                Ok(StatedBuildStep::Simulate(simulation))
            }
            RecipeKind::Remote
            | RecipeKind::RemoteTransaction
            | RecipeKind::Shielded
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs => Err(PlanError::StatedRecipe),
        }
    }
}

/// The builder call's accounts, the rent payer as the placeholder, then the implementation's
/// addresses. An account at the default address stays out: the builder that expands the section
/// holds the vault there.
fn references<'a>(
    recipe: &Recipe<'_>,
    accounts: impl Iterator<Item = Result<intents_engine::BuiltAccount<'a>, intents_engine::EngineError>>,
) -> Result<Vec<Address>, PlanError> {
    let called = accounts.map(|account| account.map(|account| *account.address)).collect::<Result<Vec<_>, _>>()?;

    Ok(called
        .into_iter()
        .chain([PAYER_RENT_PLACEHOLDER])
        .chain(recipe.implementation().implementation_addresses()?.iter().copied())
        .collect())
}

/// The section with each address as a reference into `references`, or in full when they do not
/// hold it (`intents_spec::builder::CompactSection`).
fn compact_section(section: &[u8], references: &[Address]) -> Result<Vec<u8>, PlanError> {
    let address = |address: &[u8; 32]| {
        let found = references
            .iter()
            .take(usize::from(INLINE))
            .position(|reference| reference.0 == *address && *reference != Address::default());

        match found.and_then(|index| u8::try_from(index).ok()) {
            Some(index) => vec![index],
            None => [&[INLINE][..], address].concat(),
        }
    };
    let mut rest = section;
    let mut compact = Vec::new();

    while !rest.is_empty() {
        let (header, tail) = rest.split_first_chunk::<SECTION_HEADER_LEN>().ok_or(PlanError::NoBuilderResult)?;
        let (program, [num_accounts, low, high]) = header.split_at(32) else { return Err(PlanError::NoBuilderResult) };
        compact.extend(address(program.try_into().map_err(|_| PlanError::NoBuilderResult)?));
        compact.extend([*num_accounts, *low, *high]);

        let metas_len = usize::from(*num_accounts).saturating_mul(SECTION_META_LEN);
        let (metas, tail) = tail.split_at_checked(metas_len).ok_or(PlanError::NoBuilderResult)?;
        for meta in metas.as_chunks::<SECTION_META_LEN>().0 {
            let (meta_address, [role]) = meta.split_at(32) else { return Err(PlanError::NoBuilderResult) };
            compact.extend(address(meta_address.try_into().map_err(|_| PlanError::NoBuilderResult)?));
            compact.push(*role);
        }

        let (data, tail) =
            tail.split_at_checked(usize::from(u16::from_le_bytes([*low, *high]))).ok_or(PlanError::NoBuilderResult)?;
        compact.extend_from_slice(data);
        rest = tail;
    }

    Ok(compact)
}

/// An instruction header of a builder's section: the program, the account count, and the data length.
const SECTION_HEADER_LEN: usize = 32 + 1 + 2;
const SECTION_META_LEN: usize = 32 + 1;

/// Copies both documents out of the registry's version accounts.
fn documents_in<C: Chain>(chain: &C, versions: &[Address; 2]) -> Result<[Vec<u8>; 2], PlanError> {
    let [interface, implementation] = versions;

    Ok([read_version(chain, interface)?.to_vec(), read_version(chain, implementation)?.to_vec()])
}

/// The instructions in the layout of the instruction section.
fn section_bytes(instructions: &[Instruction]) -> Result<Vec<u8>, PlanError> {
    instructions.iter().try_fold(Vec::new(), |mut bytes, instruction| {
        let metas =
            instruction.accounts.iter().map(|meta| Ok(AccountMetaV1 { address: meta.address, role: meta.role.into() }));
        write_instruction(
            &mut |piece| bytes.extend_from_slice(piece),
            instruction.program,
            metas,
            &instruction.data,
            || PlanError::too_long(instruction.data.len()),
        )?;

        Ok(bytes)
    })
}

fn build_bytes(section: &[u8], bumps: &[u8], extra: &[Address], outputs: &[u8]) -> Result<Vec<u8>, PlanError> {
    let extra: Vec<u8> = extra.iter().flat_map(|address| address.0).collect();

    Ok([listed(section, 1)?, listed(bumps, 1)?, listed(&extra, 32)?, listed(outputs, 1)?].concat())
}

/// `bytes`, which hold items of `item_len`, behind a `u32` count of items.
fn listed(bytes: &[u8], item_len: usize) -> Result<Vec<u8>, PlanError> {
    let count = bytes.len().checked_div(item_len).and_then(|count| u32::try_from(count).ok());
    let count = count.ok_or_else(|| PlanError::too_long(bytes.len()))?;

    Ok([&count.to_le_bytes()[..], bytes].concat())
}
