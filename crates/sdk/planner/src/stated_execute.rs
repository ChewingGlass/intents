//! Plans the `execute` that a multisig proposal stores for its stated intent. The multisig's vault
//! pays the fee and the rent of that `execute`, because the vault is the only signer when it runs.
//! The stored `execute` declares no principal, no relay fee and no guards.
//!
//! The planner builds the stated intent at the top level, over the builder's `MoreAccounts` rounds,
//! as it does a step of its own. `execute` compares the outputs with its own build when the
//! multisig calls it.

use intents_engine::{Chain, NoAccounts, Payers, Recipe, Rent, Resolution, RENT_SYSVAR};
use intents_render::{Value, Values};
use intents_spec::{Address, Index, Intent, RecipeKind, Runs};

use crate::builder_pins::{self, PinAccounts};
use crate::execute::{BundleTerms, ResultTopUp, StepInputs};
use crate::nested::{absent, NestedCall};
use crate::plan::Built;
use crate::registry::{intent_versions, read_version};
use crate::segment::{Earlier, MAX_BUILDER_ROUNDS};
use crate::simulation::{state_signing_accounts, BuilderAnswer, BuilderResult, StagedBuild, StagedCall};
use crate::{Delivery, PlanError, Simulation, SimulationResult};

pub(crate) enum StatedExecuteStep {
    Fetch(Vec<Address>),
    Simulate(Simulation),
    Planned(NestedCall),
}

pub(crate) struct StatedExecutePlanner {
    intent: Vec<u8>,
    versions: [Address; 2],
    /// The account that the outer recipe names to pay for the stated intent.
    vault: Address,
    /// The program that stores the `execute` and runs it.
    runner: Option<Address>,
    terms: StoredTerms,
    extra_accounts: Vec<Address>,
    builder_simulations: usize,
    build: Build,
}

enum Build {
    Resolving,
    AwaitingBuilder(StagedCall),
    Staged(StagedBuild),
}

/// The terms that the outer intent gives the stored `execute`, by the names of its inputs
/// `expiresAt` and `rentCap`. A builder refuses a stored `execute` with other terms.
struct StoredTerms {
    expires_at: u64,
    rent_cap: u64,
}

impl StoredTerms {
    fn of(recipe: &Recipe<'_>) -> Result<Self, PlanError> {
        Ok(Self {
            expires_at: optional_input(recipe, b"expiresAt")?.unwrap_or(u64::MAX),
            rent_cap: optional_input(recipe, b"rentCap")?.unwrap_or(0),
        })
    }
}

fn optional_input(recipe: &Recipe<'_>, name: &[u8]) -> Result<Option<u64>, PlanError> {
    let interface = recipe.interface();
    let named =
        (0u8..).zip(interface.inputs()?).find(|(_, input)| interface.text(input.name).is_ok_and(|text| text == name));
    let Some((index, _)) = named else { return Ok(None) };

    match Values::new(recipe, &NoAccounts).input(Index::new(index))?.value {
        Value::Unsigned(value) => u64::try_from(value).map(Some).map_err(|_| PlanError::StatedRecipe),
        Value::Absent
        | Value::Signed(_)
        | Value::Bool(_)
        | Value::Address(_)
        | Value::Text(_)
        | Value::Bytes(_)
        | Value::List(_) => Ok(None),
    }
}

impl StatedExecutePlanner {
    /// `None` when the recipe states no intent.
    pub(crate) fn new(recipe: &Recipe<'_>) -> Result<Option<Self>, PlanError> {
        let Some(stated) = recipe.stated_intent()? else { return Ok(None) };

        Ok(Some(Self {
            intent: stated.to_vec(),
            versions: intent_versions(&Intent::parse(stated)?)?,
            vault: *recipe.stated_payer()?.ok_or(PlanError::StatedRecipe)?,
            runner: recipe.stored_message()?.map(|message| message.program),
            terms: StoredTerms::of(recipe)?,
            extra_accounts: Vec::new(),
            builder_simulations: 0,
            build: Build::Resolving,
        }))
    }

    pub(crate) fn next<C: Chain>(
        &mut self,
        earlier: &Earlier<'_, C>,
        funder: Address,
        scratch: Address,
    ) -> Result<StatedExecuteStep, PlanError> {
        let missing = absent(earlier.chain, self.versions.into_iter().chain([RENT_SYSVAR]));

        if !missing.is_empty() {
            return Ok(StatedExecuteStep::Fetch(missing));
        }

        let [interface, implementation] = self.versions;
        let interface = read_version(earlier.chain, &interface)?;
        let implementation = read_version(earlier.chain, &implementation)?;
        let (intent, vault) = (self.intent.clone(), self.vault);
        let mut recipe = Recipe::parse(interface, implementation, &intent, Payers { fee: &vault, rent: &vault })?;

        if recipe.implementation().runs()? != Runs::Execute {
            return Err(PlanError::StatedRecipe);
        }

        if let Resolution::Missing(missing) = recipe.resolve(earlier.chain)? {
            return Ok(StatedExecuteStep::Fetch(missing.addresses().copied().collect()));
        }

        let program_data = match builder_pins::for_segment(&recipe, earlier.chain, Delivery::Registry)? {
            PinAccounts::Fetch(missing) => return Ok(StatedExecuteStep::Fetch(missing)),
            PinAccounts::Ready(program_data) => program_data,
        };

        match (recipe.implementation().recipe()?, core::mem::replace(&mut self.build, Build::Resolving)) {
            (RecipeKind::Static, _) => {
                let built = Built::from_static(&recipe, earlier.chain)?;

                self.planned(&recipe, &built, &program_data, earlier.chain)
            }
            (RecipeKind::Program, Build::Staged(built)) => {
                let built = Built::from_staged(&recipe, built)?;

                self.planned(&recipe, &built, &program_data, earlier.chain)
            }
            (RecipeKind::Program, Build::Resolving) => self.simulate_builder(&mut recipe, earlier, funder, scratch),
            (RecipeKind::Program, Build::AwaitingBuilder(_)) => Err(PlanError::OutOfOrder),
            (
                RecipeKind::Remote
                | RecipeKind::RemoteTransaction
                | RecipeKind::Shielded
                | RecipeKind::Read
                | RecipeKind::RemoteOutputs,
                _,
            ) => Err(PlanError::StatedRecipe),
        }
    }

    /// Takes the builder's result. `next` then returns the stored `execute`, or the next simulation.
    pub(crate) fn simulated(&mut self, result: SimulationResult) -> Result<(), PlanError> {
        let Build::AwaitingBuilder(call) = core::mem::replace(&mut self.build, Build::Resolving) else {
            return Err(PlanError::OutOfOrder);
        };

        match BuilderAnswer::read(call, result)?.result()? {
            BuilderResult::Built(built) => self.build = Build::Staged(built),
            BuilderResult::MoreAccounts(addresses) => self.extra_accounts.extend_from_slice(addresses),
        }

        Ok(())
    }

    fn simulate_builder<C: Chain>(
        &mut self,
        recipe: &mut Recipe<'_>,
        earlier: &Earlier<'_, C>,
        funder: Address,
        scratch: Address,
    ) -> Result<StatedExecuteStep, PlanError> {
        if self.builder_simulations == MAX_BUILDER_ROUNDS {
            return Err(PlanError::TooManyRounds);
        }

        let signing = state_signing_accounts(recipe, earlier.chain, &self.extra_accounts, &[])?;
        let call = recipe.builder_call(earlier.chain, &self.extra_accounts)?;
        let simulation = Simulation {
            state: earlier.state.to_vec(),
            ..Simulation::staged(&call, &signing, earlier.instructions, funder, scratch)?
        };

        self.builder_simulations = self.builder_simulations.saturating_add(1);
        self.build = Build::AwaitingBuilder(simulation.staged_call()?);

        Ok(StatedExecuteStep::Simulate(simulation))
    }

    /// The runner calls the registry, so the stated intent cannot call the runner again.
    fn check_reentry(&self, built: &Built) -> Result<(), PlanError> {
        let reentered = self.runner.filter(|runner| built.instructions.iter().any(|call| call.program == *runner));

        reentered.map_or(Ok(()), |runner| Err(PlanError::StoredExecuteReenters(runner)))
    }

    /// The stored `execute` of the built step.
    fn planned<C: Chain>(
        &self,
        recipe: &Recipe<'_>,
        built: &Built,
        program_data: &[Address],
        chain: &C,
    ) -> Result<StatedExecuteStep, PlanError> {
        self.check_reentry(built)?;

        let rent = Rent::from_sysvar(chain.account(&RENT_SYSVAR).ok_or(PlanError::Unresolved)?.data)?;
        let inputs = StepInputs {
            recipe,
            intent: &self.intent,
            chained: &[],
            built,
            extra_accounts: &self.extra_accounts,
            rent_cap: self.terms.rent_cap,
            nested: &[],
            program_data,
            principals: Vec::new(),
            result: ResultTopUp::of(recipe, chain, &rent)?,
        };
        let terms = BundleTerms { expires_at: self.terms.expires_at, ..BundleTerms::default() };
        let execute = terms.execute(recipe.payers(), &[&inputs.step()?], chain)?;

        Ok(StatedExecuteStep::Planned(NestedCall { data: execute.data, accounts: execute.accounts }))
    }
}
