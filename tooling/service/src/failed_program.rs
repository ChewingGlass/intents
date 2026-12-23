//! The program that failed first in a transaction's logs. Each caller of a failed program logs the
//! same failure after it, so only the innermost failure names the program that gave the error code.

/// Anchor's text of an error, as the failed program logged it.
#[derive(Debug, PartialEq, Eq)]
pub struct AnchorErrorText<'a> {
    pub name: &'a str,
    code: u32,
    pub message: &'a str,
}

impl<'a> AnchorErrorText<'a> {
    fn parse(log: &'a str) -> Option<Self> {
        let (_, named) = log.strip_prefix("AnchorError ")?.split_once("Error Code: ")?;
        let (name, numbered) = named.split_once(". Error Number: ")?;
        let (code, message) = numbered.split_once(". Error Message: ")?;

        Some(Self { name, code: code.parse().ok()?, message: message.trim_end_matches('.') })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FailureReason<'a> {
    Custom { code: u32, anchor: Option<AnchorErrorText<'a>> },
    Runtime(&'a str),
}

#[derive(Debug, PartialEq, Eq)]
pub struct FailedProgram<'a> {
    pub program: &'a str,
    pub reason: FailureReason<'a>,
}

struct Frame<'a> {
    program: &'a str,
    anchor: Option<AnchorErrorText<'a>>,
}

impl<'a> Frame<'a> {
    fn failed(self, reason: &'a str) -> FailedProgram<'a> {
        let code = reason.strip_prefix("custom program error: 0x").and_then(|code| u32::from_str_radix(code, 16).ok());
        let reason = match code {
            Some(code) => FailureReason::Custom { code, anchor: self.anchor.filter(|anchor| anchor.code == code) },
            None => FailureReason::Runtime(reason),
        };

        FailedProgram { program: self.program, reason }
    }
}

enum LogLine<'a> {
    Invoke { program: &'a str, depth: usize },
    Success { program: &'a str },
    Failed { program: &'a str, reason: &'a str },
    Said(&'a str),
    Truncated,
    Other,
}

impl<'a> LogLine<'a> {
    fn parse(line: &'a str) -> Self {
        if line == "Log truncated" {
            return Self::Truncated;
        }

        if let Some(said) = line.strip_prefix("Program log: ") {
            return Self::Said(said);
        }

        let Some((program, event)) = line.strip_prefix("Program ").and_then(|rest| rest.split_once(' ')) else {
            return Self::Other;
        };
        let depth = || event.strip_prefix("invoke [")?.strip_suffix(']')?.parse().ok();

        match (event, event.strip_prefix("failed: "), depth()) {
            _ if program.ends_with(':') => Self::Other,
            ("success", _, _) => Self::Success { program },
            (_, Some(reason), _) => Self::Failed { program, reason },
            (_, _, Some(depth)) => Self::Invoke { program, depth },
            _ => Self::Other,
        }
    }
}

/// `None` when the logs do not prove which program failed first. A truncated log drops long lines and
/// keeps later short ones, so no line after the cut is proof.
pub fn failed_program(logs: &[String]) -> Option<FailedProgram<'_>> {
    let mut frames: Vec<Frame<'_>> = Vec::new();

    for line in logs {
        match LogLine::parse(line) {
            LogLine::Invoke { program, depth } => {
                frames.push(Frame { program, anchor: None });

                if frames.len() != depth {
                    return None;
                }
            }
            LogLine::Success { program } => {
                frames.pop().filter(|frame| frame.program == program)?;
            }
            LogLine::Failed { program, reason } => {
                let frame = frames.pop().filter(|frame| frame.program == program)?;

                return Some(frame.failed(reason));
            }
            LogLine::Said(said) => {
                if let (Some(frame), Some(anchor)) = (frames.last_mut(), AnchorErrorText::parse(said)) {
                    frame.anchor = Some(anchor);
                }
            }
            LogLine::Truncated => return None,
            LogLine::Other => {}
        }
    }

    None
}

#[cfg(test)]
pub(crate) mod fixtures {
    //! The lines that LiteSVM and an RPC give, with the addresses of the deployed programs.

    pub const REGISTRY: &str = "RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky";
    pub const SQUADS: &str = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";
    pub const SQUADS_BUILDER: &str = "Sqbdxhm8iPDKepzu9rwNCFLevBeZjB1oSDZhFouLYBr";
    pub const GUARD: &str = "3tjNFiqSj6MxhKw7vPn8hxkj6z5y4R2VvrfTNpMi42Tm";
    pub const STALE_PROPOSAL: &str =
        "AnchorError caused by account: proposal. Error Code: StaleProposal. Error Number: 6007. Error Message: Proposal is stale.";

    /// A run in which `inner` fails with `reason` under the registry, after it logged `said`.
    pub fn under_registry(inner: &str, said: &[&str], reason: &str) -> Vec<String> {
        [
            "Program ComputeBudget111111111111111111111111111111 invoke [1]".to_owned(),
            "Program ComputeBudget111111111111111111111111111111 success".to_owned(),
            format!("Program {REGISTRY} invoke [1]"),
            format!("Program {SQUADS_BUILDER} invoke [2]"),
            format!("Program {SQUADS_BUILDER} consumed 11767 of 47065 compute units"),
            format!("Program return: {SQUADS_BUILDER} ASIAAAABNxsDzoz2FXI="),
            format!("Program {SQUADS_BUILDER} success"),
            format!("Program {inner} invoke [2]"),
        ]
        .into_iter()
        .chain(said.iter().map(|said| format!("Program log: {said}")))
        .chain([
            format!("Program {inner} consumed 20279 of 61570 compute units"),
            format!("Program {inner} failed: {reason}"),
            format!("Program {REGISTRY} consumed 40237 of 1399550 compute units"),
            format!("Program {REGISTRY} failed: {reason}"),
        ])
        .collect()
    }

    /// A run in which the registry itself fails with `code`.
    pub fn registry_failure(code: u32) -> Vec<String> {
        vec![
            format!("Program {REGISTRY} invoke [1]"),
            format!("Program {GUARD} invoke [2]"),
            format!("Program {GUARD} consumed 2973 of 1389385 compute units"),
            format!("Program {GUARD} success"),
            format!("Program {REGISTRY} consumed 23648 of 1399550 compute units"),
            format!("Program {REGISTRY} failed: custom program error: 0x{code:x}"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{under_registry, REGISTRY, SQUADS, STALE_PROPOSAL};
    use super::*;

    #[test]
    fn the_innermost_failure_names_the_program_and_its_own_anchor_error() {
        let logs = under_registry(SQUADS, &[STALE_PROPOSAL], "custom program error: 0x1777");

        let anchor = AnchorErrorText { name: "StaleProposal", code: 6007, message: "Proposal is stale" };
        let reason = FailureReason::Custom { code: 6007, anchor: Some(anchor) };
        assert_eq!(failed_program(&logs), Some(FailedProgram { program: SQUADS, reason }));
    }

    /// A program can log one error, then fail with another.
    #[test]
    fn an_anchor_error_of_another_code_does_not_explain_the_failure() {
        let logs = under_registry(SQUADS, &[STALE_PROPOSAL], "custom program error: 0x1");

        let reason = FailureReason::Custom { code: 1, anchor: None };
        assert_eq!(failed_program(&logs), Some(FailedProgram { program: SQUADS, reason }));
    }

    #[test]
    fn a_failure_without_a_code_keeps_the_runtimes_reason() {
        let logs = under_registry(SQUADS, &[], "instruction requires an initialized account");

        let reason = FailureReason::Runtime("instruction requires an initialized account");
        assert_eq!(failed_program(&logs), Some(FailedProgram { program: SQUADS, reason }));
    }

    #[test]
    fn a_program_cannot_log_a_failure_of_another_program() {
        let logs = under_registry(SQUADS, &["failed: custom program error: 0x1798"], "custom program error: 0x1777");

        assert_eq!(failed_program(&logs).map(|failed| failed.program), Some(SQUADS));
    }

    /// The cut drops the innermost failure and keeps the registry's shorter line.
    #[test]
    fn a_truncated_log_names_no_program() {
        let failed_line = format!("Program {SQUADS} failed: custom program error: 0x1777");
        let logs: Vec<String> = under_registry(SQUADS, &[], "custom program error: 0x1777")
            .into_iter()
            .map(|line| if line == failed_line { "Log truncated".to_owned() } else { line })
            .collect();

        assert!(logs.iter().any(|line| line.starts_with(&format!("Program {REGISTRY} failed"))));
        assert_eq!(failed_program(&logs), None);
    }

    #[test]
    fn a_log_without_its_first_lines_names_no_program() {
        let logs = under_registry(SQUADS, &[], "custom program error: 0x1777");
        let start = logs.iter().position(|line| line.contains("consumed 20279")).unwrap();

        assert_eq!(failed_program(&logs[start..]), None);
        assert_eq!(failed_program(&[]), None);
    }
}
