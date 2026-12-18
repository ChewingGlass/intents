//! Whether a stated intent builds the instructions that a read says an account holds (`DESIGN.md`,
//! 4.20), with no IO. A read's `intent` output can name the hash of those instructions and their rent
//! payer. The check builds the intent as a vote builds its output intent, and compares only the
//! hash, so it renders no message. It proves nothing onchain: a vote still builds the output intent again.

use intents_engine::Chain;
use intents_spec::Address;

use crate::execute::BundleTerms;
use crate::output_intent::{OutputIntentPlanner, OutputIntentStep};
use crate::read::Funder;
use crate::segment::Earlier;
use crate::{OutputIntent, PlanError, Simulation, SimulationResult};

/// What the caller does next for the check.
#[derive(Debug)]
pub enum CheckStep {
    /// Fetch these accounts, then call `next` again.
    Fetch(Vec<Address>),
    /// Simulate the builder call and pass the result to `simulated`, then call `next` again.
    Simulate(Simulation),
    /// The intent builds instructions that hash to the expected hash, or it does not.
    Done(bool),
}

pub struct StatedCheck<'a> {
    planner: OutputIntentPlanner<'a>,
    funder: Funder,
    scratch: Address,
}

impl<'a> StatedCheck<'a> {
    /// `scratch` is any address that holds no account, where a builder simulation writes its result.
    pub fn new(
        stated: &'a OutputIntent<'a>,
        expected: [u8; 32],
        funder: Funder,
        scratch: Address,
    ) -> Result<Self, PlanError> {
        Ok(Self { planner: OutputIntentPlanner::new(stated, expected, Vec::new())?, funder, scratch })
    }

    /// A build that the intent's builder refuses, or a part that cannot be an output intent, fails the check.
    pub fn next<C: Chain>(&mut self, chain: &C) -> Result<CheckStep, PlanError> {
        let state = self.funder.state();
        let terms = BundleTerms::default();
        let earlier = Earlier { instructions: &[], steps: &[], terms: &terms, fee: 0, chain, state: &state };

        match self.planner.build(&earlier, self.funder.address(), self.scratch)? {
            Some(OutputIntentStep::Fetch(addresses)) => Ok(CheckStep::Fetch(addresses)),
            Some(OutputIntentStep::Simulate(simulation)) => Ok(CheckStep::Simulate(simulation)),
            Some(OutputIntentStep::Planned(_)) => Err(PlanError::OutOfOrder),
            None => Ok(CheckStep::Done(self.planner.builds_expected()?)),
        }
    }

    pub fn simulated(&mut self, result: SimulationResult) -> Result<(), PlanError> {
        self.planner.simulated(result)
    }
}
