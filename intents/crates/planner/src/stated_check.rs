//! Whether a stated intent builds the instructions that a read says an account holds (`DESIGN.md`,
//! 4.20), with no IO. A read's `intent` output can name the hash of those instructions and their rent
//! payer (spec 1.11). The check builds the intent as a vote builds its witness, and compares only the
//! hash, so it renders no message. It proves nothing onchain: a vote still builds the witness again.

use sdp_intents_engine::Chain;
use sdp_intents_spec::Address;

use crate::read::Funder;
use crate::segment::Earlier;
use crate::witness::{WitnessPlanner, WitnessStep};
use crate::{PlanError, Simulation, SimulationResult, Witness};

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
    planner: WitnessPlanner<'a>,
    funder: Funder,
    scratch: Address,
}

impl<'a> StatedCheck<'a> {
    /// `scratch` is any address that holds no account, where a builder simulation writes its result.
    pub fn new(
        stated: &'a Witness<'a>,
        expected: [u8; 32],
        funder: Funder,
        scratch: Address,
    ) -> Result<Self, PlanError> {
        Ok(Self { planner: WitnessPlanner::new(stated, expected, Vec::new())?, funder, scratch })
    }

    /// A build that the intent's builder refuses, or a part that cannot be a witness, fails the check.
    pub fn next<C: Chain>(&mut self, chain: &C) -> Result<CheckStep, PlanError> {
        let state = self.funder.state();
        let earlier = Earlier { instructions: &[], fee: 0, chain, state: &state };

        match self.planner.build(&earlier, self.funder.address(), self.scratch)? {
            Some(WitnessStep::Fetch(addresses)) => Ok(CheckStep::Fetch(addresses)),
            Some(WitnessStep::Simulate(simulation)) => Ok(CheckStep::Simulate(simulation)),
            Some(WitnessStep::Planned(_)) => Err(PlanError::OutOfOrder),
            None => Ok(CheckStep::Done(self.planner.builds_expected()?)),
        }
    }

    pub fn simulated(&mut self, result: SimulationResult) -> Result<(), PlanError> {
        self.planner.simulated(result)
    }
}
