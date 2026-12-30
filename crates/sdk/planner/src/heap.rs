//! The heap frame of a plan. Each simulation runs in the runtime's default frame of 32 KiB first.
//! A plan requests a larger frame only when a simulation runs out of heap there. It then takes the
//! next frame of a short ladder and runs the same simulation again, so the plan ends with the
//! smallest frame of the ladder in which every simulation ran.

use crate::simulation::{Simulation, SimulationResult};
use crate::transaction::{DEFAULT_HEAP_SIZE, MAX_HEAP_SIZE};

/// Where the runtime maps the heap of each program invocation, and where the next region starts.
const HEAP_START: u64 = 0x3_0000_0000;
const HEAP_REGION_END: u64 = 0x4_0000_0000;

/// The runtime ends the logs of a run with this line when they pass its log limit.
const TRUNCATED_LOGS: &str = "Log truncated";

/// A heap frame that a plan can request. Each program invocation gets a heap of this size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum HeapFrame {
    /// The frame that the runtime gives a transaction that requests none.
    #[default]
    Default,
    Kib64,
    Kib128,
    Largest,
}

impl HeapFrame {
    pub(crate) fn bytes(self) -> u32 {
        match self {
            Self::Default => DEFAULT_HEAP_SIZE,
            Self::Kib64 => 64 * 1024,
            Self::Kib128 => 128 * 1024,
            Self::Largest => MAX_HEAP_SIZE,
        }
    }

    fn larger(self) -> Option<Self> {
        match self {
            Self::Default => Some(Self::Kib64),
            Self::Kib64 => Some(Self::Kib128),
            Self::Kib128 => Some(Self::Largest),
            Self::Largest => None,
        }
    }

    /// `simulation` in this frame. A fixed message runs with the budget that its signer set.
    pub(crate) fn applied(self, simulation: Simulation) -> Simulation {
        if simulation.fixed.is_some() {
            return simulation;
        }

        let budget = crate::Budget { heap_size: self.bytes(), ..simulation.transaction.budget };

        Simulation { transaction: crate::Transaction { budget, ..simulation.transaction }, ..simulation }
    }

    /// The next frame, when `result` shows that `asked` ran out of heap in this frame.
    pub(crate) fn after_run(self, asked: &Simulation, result: &SimulationResult) -> Option<Self> {
        let ran_out = asked.fixed.is_none() && self.ran_out(result);

        ran_out.then(|| self.larger()).flatten()
    }

    /// Whether a program failed by an access past this frame. A program whose allocator reaches the
    /// end of the frame writes there, and the runtime stops it with `ProgramFailedToComplete`. When
    /// the logs are truncated, the line that names the address is lost, so the failure may be one.
    fn ran_out(self, result: &SimulationResult) -> bool {
        let failed_to_complete = result.error.as_deref().is_some_and(|error| error.contains("ProgramFailedToComplete"));
        let past_frame = HEAP_START.saturating_add(u64::from(self.bytes()))..HEAP_REGION_END;
        let violated = result.logs.iter().filter_map(|line| violated_address(line)).any(|at| past_frame.contains(&at));
        let truncated = result.logs.last().is_some_and(|line| line == TRUNCATED_LOGS);

        failed_to_complete && (violated || truncated)
    }
}

/// The address of the access violation that `line` reports, such as
/// `Program … failed: Access violation writing 8 bytes at address 0x300008010 (in unallocated region)`.
fn violated_address(line: &str) -> Option<u64> {
    let (_, violation) = line.split_once("Access violation")?;
    let (_, address) = violation.split_once("at address 0x")?;
    let digits = address.split(|character: char| !character.is_ascii_hexdigit()).next()?;

    u64::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Budget, FixedMessage, Transaction};
    use intents_spec::Address;

    const VIOLATION_PAST_DEFAULT: &str =
        "Program RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky failed: Access violation writing 8 bytes at address 0x300008010 (in unallocated region)";
    const FAILED_TO_COMPLETE: &str = "InstructionError(2, ProgramFailedToComplete)";

    fn simulation() -> Simulation {
        let transaction = Transaction {
            fee_payer: Address([1; 32]),
            instructions: Vec::new(),
            budget: Budget::UNMEASURED,
            priority_fee_lamports: 0,
        };

        Simulation { transaction, observe: Vec::new(), fixed: None, state: Vec::new() }
    }

    fn failed(error: &str, logs: &[&str]) -> SimulationResult {
        SimulationResult {
            error: Some(error.to_owned()),
            logs: logs.iter().map(|line| (*line).to_owned()).collect(),
            ..SimulationResult::default()
        }
    }

    #[test]
    fn a_write_past_the_frame_takes_the_next_frame() {
        let result = failed(FAILED_TO_COMPLETE, &[VIOLATION_PAST_DEFAULT]);

        assert_eq!(HeapFrame::Default.after_run(&simulation(), &result), Some(HeapFrame::Kib64));
        assert_eq!(HeapFrame::Kib64.after_run(&simulation(), &result), None);
        assert_eq!(HeapFrame::Largest.after_run(&simulation(), &failed(FAILED_TO_COMPLETE, &["Log truncated"])), None);
    }

    /// An access violation outside the heap region, or a failure of another kind, keeps the frame.
    #[test]
    fn another_failure_keeps_the_frame() {
        let in_stack = VIOLATION_PAST_DEFAULT.replace("0x300008010", "0x200001000");
        let in_input = VIOLATION_PAST_DEFAULT.replace("0x300008010", "0x400000010");
        let kept = [
            failed(FAILED_TO_COMPLETE, &[&in_stack]),
            failed(FAILED_TO_COMPLETE, &[&in_input]),
            failed(FAILED_TO_COMPLETE, &["Program log: panicked at src/lib.rs:1:1"]),
            failed("InstructionError(2, Custom(6001))", &[VIOLATION_PAST_DEFAULT]),
            failed("InstructionError(2, Custom(6001))", &["Log truncated"]),
            SimulationResult::default(),
        ];

        for result in kept {
            assert_eq!(HeapFrame::Default.after_run(&simulation(), &result), None, "{result:?}");
        }
    }

    /// Truncated logs lose the line that names the address, so the next frame decides.
    #[test]
    fn truncated_logs_take_the_next_frame() {
        let result = failed(FAILED_TO_COMPLETE, &["Program log: swap", "Log truncated"]);

        assert_eq!(HeapFrame::Kib64.after_run(&simulation(), &result), Some(HeapFrame::Kib128));
    }

    #[test]
    fn a_fixed_message_keeps_its_budget() {
        let fixed =
            Simulation { fixed: Some(FixedMessage { bytes: vec![1], lookup_tables: Vec::new() }), ..simulation() };
        let result = failed(FAILED_TO_COMPLETE, &[VIOLATION_PAST_DEFAULT]);

        assert_eq!(HeapFrame::Default.after_run(&fixed, &result), None);
        assert_eq!(HeapFrame::Largest.applied(fixed.clone()), fixed);
        assert_eq!(HeapFrame::Kib128.applied(simulation()).transaction.budget.heap_size, 128 * 1024);
    }
}
