use sha2::{Digest as _, Sha256};

use intents_engine::{Chain, Payers, Recipe, Resolution};
use intents_spec::{Address, RecipeKind, Runs, Versioned};

use crate::chained::unmeasured_inputs;
use crate::nested::{self, NestedCall};
use crate::plan::{builder_program, Built};
use crate::remote::{self, RemoteAnswer, RemoteBody};
use crate::shielded::{self};
use crate::simulation::{BuilderRounds, ResultRoom, StagedCall};
use crate::stated_execute::{StatedExecutePlanner, StatedExecuteStep};
use crate::{Digests, IntentDocuments, PlanError, Simulation, SimulationResult};

use super::{Earlier, SegmentForm, SegmentPlace, SegmentPlanner, SegmentStep, State};

/// What a segment would fetch now: whether its recipe resolves without more accounts, and the
/// accounts that it names and the chain does not hold.
pub(crate) struct FetchNeed {
    pub(crate) resolves: bool,
    pub(crate) addresses: Vec<Address>,
}

impl<'a> SegmentPlanner<'a> {
    pub(crate) fn new(
        documents: IntentDocuments<'a>,
        payers: Payers<'a>,
        priority_fee_lamports: u64,
        place: SegmentPlace<'a>,
    ) -> Result<Self, PlanError> {
        let IntentDocuments { interface, implementation, intent, chained, .. } = documents;
        let recipe = match chained.is_empty() {
            true => Recipe::parse(interface, implementation, intent, payers)?,
            false => Recipe::parse_unmeasured(interface, implementation, intent, payers, unmeasured_inputs(chained)?)?,
        };

        if recipe.interface().is_read() {
            return Err(PlanError::ReadInterface);
        }

        if !documents.nested.is_empty() && recipe.stated_intent()?.is_some() {
            return Err(PlanError::NestedCallDiffers);
        }

        let digests = Digests {
            interface: Sha256::digest(interface).into(),
            implementation: Sha256::digest(implementation).into(),
        };

        let form = match (place.delivery, recipe.implementation().runs()?) {
            (crate::Delivery::BuiltOnly, _) => SegmentForm::BuiltOnly,
            (crate::Delivery::Registry, Runs::Direct) => SegmentForm::Direct,
            (crate::Delivery::Registry, Runs::Execute) => SegmentForm::Execute,
        };

        if !chained.is_empty() && form != SegmentForm::Execute {
            return Err(PlanError::ChainNotExecuted);
        }

        let room = room_of(&recipe, form)?;

        Ok(Self {
            recipe,
            documents,
            chained: Vec::new(),
            estimates: place.estimates,
            read_outputs: place.read_outputs,
            digests,
            priority_fee_lamports,
            form,
            scratch: place.scratch,
            labels: place.labels,
            display_names: place.display_names,
            delivery: place.delivery,
            rounds: BuilderRounds { room, ..BuilderRounds::default() },
            nested: nested_calls(documents.nested)?,
            state: match chained.is_empty() {
                true => State::Resolving,
                false => State::Estimating,
            },
        })
    }

    pub(crate) fn next<C: Chain>(&mut self, earlier: &Earlier<'_, C>) -> Result<SegmentStep, PlanError> {
        match core::mem::replace(&mut self.state, State::Finished) {
            State::Estimating => {
                self.estimate(earlier.measured)?;
                self.resolve(earlier)
            }
            State::Resolving => self.resolve(earlier),
            State::Stating(stating) => self.plan_stated_execute(*stating, earlier),
            State::Building => self.simulate_builder(earlier),
            State::Built(built) => self.simulate_segment(*built, earlier),
            State::Planned(segment) => Ok(SegmentStep::Planned(segment)),
            awaiting @ (State::AwaitingBuilder(_)
            | State::AwaitingChecks(_)
            | State::AwaitingRemote
            | State::AwaitingSpend(_)) => {
                self.state = awaiting;
                Err(PlanError::OutOfOrder)
            }
            State::Finished => Err(PlanError::OutOfOrder),
        }
    }

    pub(crate) fn simulated(&mut self, result: SimulationResult) -> Result<(), PlanError> {
        match core::mem::replace(&mut self.state, State::Finished) {
            State::AwaitingBuilder(call) => self.builder_result(call, result),
            State::AwaitingChecks(checking) => self.checked(*checking, result),
            State::Stating(mut stating) => {
                stating.simulated(result)?;
                self.state = State::Stating(stating);

                Ok(())
            }
            other @ (State::Estimating
            | State::Resolving
            | State::Building
            | State::AwaitingRemote
            | State::AwaitingSpend(_)
            | State::Built(_)
            | State::Planned(_)
            | State::Finished) => {
                self.state = other;
                Err(PlanError::OutOfOrder)
            }
        }
    }

    pub(crate) fn called(&mut self, answer: RemoteAnswer) -> Result<(), PlanError> {
        match core::mem::replace(&mut self.state, State::Finished) {
            State::AwaitingRemote => {
                let RemoteAnswer { body, outputs } = answer;
                let built = match (self.recipe.implementation().recipe()?, body) {
                    (RecipeKind::RemoteTransaction, RemoteBody::Transaction(frozen)) => {
                        Built::from_frozen(&self.recipe, frozen, &outputs, self.priority_fee_lamports, self.delivery)?
                    }
                    (RecipeKind::Remote, RemoteBody::Instructions(instructions)) => {
                        Built::from_remote(&self.recipe, instructions, &outputs)?
                    }
                    (RecipeKind::Remote, RemoteBody::Transaction(_))
                    | (RecipeKind::RemoteTransaction, RemoteBody::Instructions(_)) => {
                        return Err(PlanError::RemoteAnswerKind)
                    }
                    (
                        RecipeKind::Static
                        | RecipeKind::Program
                        | RecipeKind::Shielded
                        | RecipeKind::Read
                        | RecipeKind::RemoteOutputs,
                        _,
                    ) => return Err(PlanError::OutOfOrder),
                };

                self.state = State::Built(Box::new(built));
                Ok(())
            }
            State::AwaitingSpend(spend) => {
                self.state = State::Built(Box::new(shielded::built(&self.recipe, &spend, answer)?));
                Ok(())
            }
            other @ (State::Estimating
            | State::Resolving
            | State::Stating(_)
            | State::Building
            | State::AwaitingBuilder(_)
            | State::Built(_)
            | State::AwaitingChecks(_)
            | State::Planned(_)
            | State::Finished) => {
                self.state = other;
                Err(PlanError::OutOfOrder)
            }
        }
    }

    pub(super) fn call_remote(&mut self) -> Result<SegmentStep, PlanError> {
        self.state = State::AwaitingRemote;

        Ok(SegmentStep::Call(remote::call(&self.recipe, self.priority_fee_lamports)?))
    }

    /// A shielded spend is built by the caller, which holds the spender's keys.
    pub(super) fn call_shielded<C: Chain>(&mut self, earlier: &Earlier<'_, C>) -> Result<SegmentStep, PlanError> {
        let circuit = shielded::circuit_address(&self.recipe)?;

        if earlier.chain.account(&circuit).is_none() {
            self.state = State::Resolving;

            return Ok(SegmentStep::Fetch(vec![circuit]));
        }

        let call = shielded::call(&self.recipe, earlier.chain, self.priority_fee_lamports)?;
        self.state = State::AwaitingSpend(Box::new(call.spend.clone()));

        Ok(SegmentStep::Shield(call))
    }

    /// The accounts that the recipe needs, or none when it resolves, then every account that the
    /// segment names and that the recipe already resolved, which the chain does not hold yet. A
    /// fetch asks for all of them, so that a static recipe's accounts arrive in one call.
    pub(crate) fn accounts_to_fetch<C: Chain>(&mut self, chain: &C) -> Result<FetchNeed, PlanError> {
        let (resolves, needed): (bool, Vec<Address>) = match self.recipe.resolve(chain)? {
            Resolution::Missing(missing) => (false, missing.addresses().copied().collect()),
            Resolution::Complete => (true, Vec::new()),
        };
        let addresses = needed.into_iter().chain(self.known_accounts()?).fold(Vec::new(), |mut addresses, address| {
            if chain.account(&address).is_none() && !addresses.contains(&address) {
                addresses.push(address);
            }

            addresses
        });

        Ok(FetchNeed { resolves, addresses })
    }

    pub(super) fn resolve<C: Chain>(&mut self, earlier: &Earlier<'_, C>) -> Result<SegmentStep, PlanError> {
        let need = self.accounts_to_fetch(earlier.chain)?;

        if !need.resolves {
            self.state = State::Resolving;

            return Ok(SegmentStep::Fetch(need.addresses));
        }

        match self.recipe.implementation().recipe()? {
            RecipeKind::Static => match StatedExecutePlanner::new(&self.recipe)? {
                Some(stating) if self.nested.is_empty() => self.plan_stated_execute(stating, earlier),
                _ => self.simulate_segment(Built::from_static(&self.recipe, earlier.chain)?, earlier),
            },
            RecipeKind::Program => match StatedExecutePlanner::new(&self.recipe)? {
                Some(stating) if self.nested.is_empty() => self.plan_stated_execute(stating, earlier),
                _ => self.simulate_builder(earlier),
            },
            RecipeKind::Remote | RecipeKind::RemoteTransaction => self.call_remote(),
            RecipeKind::Shielded => self.call_shielded(earlier),
            RecipeKind::Read | RecipeKind::RemoteOutputs => Err(PlanError::ReadInterface),
        }
    }

    pub(super) fn simulate_builder<C: Chain>(&mut self, earlier: &Earlier<'_, C>) -> Result<SegmentStep, PlanError> {
        let nested_call = nested::as_borsh(&self.nested)?;
        let fee = *self.recipe.payers().fee;
        let staged = self.rounds.stage(
            &mut self.recipe,
            earlier.chain,
            &nested_call,
            earlier.instructions,
            fee,
            self.scratch,
        )?;
        let simulation = Simulation { state: earlier.state.to_vec(), ..staged };

        self.state = State::AwaitingBuilder(simulation.staged_call()?);

        Ok(SegmentStep::Simulate(simulation))
    }

    pub(super) fn plan_stated_execute<C: Chain>(
        &mut self,
        mut stating: StatedExecutePlanner,
        earlier: &Earlier<'_, C>,
    ) -> Result<SegmentStep, PlanError> {
        let step = match stating.next(earlier, *self.recipe.payers().fee, self.scratch)? {
            StatedExecuteStep::Fetch(addresses) => SegmentStep::Fetch(addresses),
            StatedExecuteStep::Simulate(simulation) => SegmentStep::Simulate(simulation),
            StatedExecuteStep::Planned(nested) => {
                self.nested = vec![nested];

                return match self.recipe.implementation().recipe()? {
                    RecipeKind::Static => {
                        self.simulate_segment(Built::from_static(&self.recipe, earlier.chain)?, earlier)
                    }
                    RecipeKind::Program
                    | RecipeKind::Remote
                    | RecipeKind::RemoteTransaction
                    | RecipeKind::Shielded
                    | RecipeKind::Read
                    | RecipeKind::RemoteOutputs => self.simulate_builder(earlier),
                };
            }
        };

        self.state = State::Stating(Box::new(stating));

        Ok(step)
    }

    pub(super) fn builder_result(&mut self, call: StagedCall, result: SimulationResult) -> Result<(), PlanError> {
        self.state = match self.rounds.answer(call, result)? {
            Some(built) => State::Built(Box::new(Built::from_staged(&self.recipe, built)?)),
            None => State::Building,
        };

        Ok(())
    }

    /// The bytes of the implementation document.
    pub(crate) fn implementation(&self) -> &'a [u8] {
        self.documents.implementation
    }

    /// The builder program of a program recipe.
    pub(super) fn builder(&self) -> Option<Address> {
        builder_program(&self.recipe)
    }
}

/// Each stored `execute` that the caller states, with the version accounts before its data.
fn nested_calls(stated: &[Vec<u8>]) -> Result<Vec<NestedCall>, PlanError> {
    stated.iter().map(|call| Ok(NestedCall::stored(Versioned::parse(call)?))).collect()
}

/// Only a step under `execute` builds again when it lands, so only its result meets the return data.
fn room_of(recipe: &Recipe<'_>, form: SegmentForm) -> Result<ResultRoom, PlanError> {
    match form {
        SegmentForm::Execute => ResultRoom::executed(recipe),
        SegmentForm::BuiltOnly | SegmentForm::Direct => Ok(ResultRoom::Unbounded),
    }
}
