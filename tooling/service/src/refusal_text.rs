//! Why a transaction failed, as one sentence for the person who signs, from the transaction's logs.

use intents_client::json::from_base58;
use intents_render::sol;
use intents_spec::chain::token::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};
use intents_spec::{Address, REGISTRY_PROGRAM};
use intents_squads::SQUADS_PROGRAM;

use crate::error_text::ErrorText;
use crate::failed_program::{failed_program, FailedProgram, FailureReason};
use crate::program_errors::{guard_error, review_error, SCOPE_GUARD, SQUADS_BUILDER};
use crate::registry_errors::registry_error;
use crate::stake_errors::{stake_error, stake_runtime_reason, STAKE_PROGRAM};
use crate::token_errors::token_error;
use crate::ErrorCode;

/// `None` when the logs do not prove which program failed.
pub fn refusal_text(logs: &[String]) -> Option<String> {
    lamport_shortfall(logs).or_else(|| failed_program(logs).map(|failed| failure_text(&failed)))
}

/// The registry's error `OutOfScope`. It covers a missing scope entry and a limit of an entry.
const OUT_OF_SCOPE: u32 = 6056;

/// The registry's errors `VersionTooNew` and `BuilderTooNew`, which the minimum version age raises.
const VERSION_TOO_NEW: u32 = 6084;
const BUILDER_TOO_NEW: u32 = 6085;

/// Whether the registry refused the plan because the scope of the wallet does not allow it.
pub fn is_out_of_scope(logs: &[String]) -> bool {
    registry_code(logs) == Some(OUT_OF_SCOPE)
}

/// The service's code for a registry refusal that the minimum version age raised.
pub fn too_new_code(logs: &[String]) -> Option<ErrorCode> {
    match registry_code(logs)? {
        VERSION_TOO_NEW => Some(ErrorCode::VersionTooNew),
        BUILDER_TOO_NEW => Some(ErrorCode::BuilderTooNew),
        _ => None,
    }
}

fn registry_code(logs: &[String]) -> Option<u32> {
    let failed = failed_program(logs).filter(|failed| from_base58(failed.program) == Some(REGISTRY_PROGRAM))?;

    match failed.reason {
        FailureReason::Custom { code, .. } => Some(code),
        FailureReason::Runtime(_) => None,
    }
}

/// The System program's log of a transfer from an account with too few lamports, such as a Squads
/// vault that holds no SOL for the rent that a stored `execute` pays from it.
fn lamport_shortfall(logs: &[String]) -> Option<String> {
    let line = logs.iter().find_map(|line| line.strip_prefix("Transfer: insufficient lamports "))?;
    let (held, needed) = line.split_once(", need ")?;

    let [held, needed] = [held.parse().ok()?, needed.parse().ok()?].map(sol);

    Some(format!("The System program refused a transfer: the paying account holds {held} SOL and needs {needed} SOL."))
}

fn failure_text(failed: &FailedProgram<'_>) -> String {
    let program = from_base58(failed.program);
    let subject = program.and_then(program_name).unwrap_or_else(|| format!("The program {}", failed.program));

    match &failed.reason {
        FailureReason::Runtime(reason) => {
            let of_stake =
                program.filter(|program| *program == STAKE_PROGRAM).and_then(|_| stake_runtime_reason(reason));

            format!("{subject} refused the plan: {}.", of_stake.unwrap_or_else(|| runtime_reason(reason)))
        }
        FailureReason::Custom { code, anchor } => {
            let known = program.and_then(|program| known_error(program, *code));
            let named = known.map(|error| (error.name, error.message));

            match named.or_else(|| anchor.as_ref().map(|anchor| (anchor.name, anchor.message))) {
                Some((name, message)) => format!("{subject} refused the plan: {message} ({name})."),
                None => format!("{subject} refused the plan with its error code {code}, and gave no reason."),
            }
        }
    }
}

fn known_error(program: Address, code: u32) -> Option<&'static ErrorText> {
    match program {
        REGISTRY_PROGRAM => registry_error(code),
        TOKEN_PROGRAM | TOKEN_2022_PROGRAM => token_error(code),
        STAKE_PROGRAM => stake_error(code),
        SCOPE_GUARD => guard_error(code),
        SQUADS_BUILDER => review_error(code),
        _ => None,
    }
}

fn program_name(program: Address) -> Option<String> {
    let name = match program {
        REGISTRY_PROGRAM => "The registry",
        TOKEN_PROGRAM | TOKEN_2022_PROGRAM => "The token program",
        STAKE_PROGRAM => "The stake program",
        SCOPE_GUARD => "The bunker's guard",
        SQUADS_BUILDER => "The Squads builder",
        SQUADS_PROGRAM => "Squads",
        _ if program == Address::default() => "The System program",
        _ => return None,
    };

    Some(name.to_owned())
}

/// The runtime's own errors that a person meets, in plain words. The runtime writes any other one in
/// words already.
fn runtime_reason(reason: &str) -> &str {
    match reason {
        "instruction requires an initialized account" => "an account that it needs does not exist",
        "Invalid account owner" => "an account that it needs does not exist, or belongs to another program",
        "missing required signature for instruction" => "a signature that it needs is missing",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use crate::failed_program::fixtures::{
        registry_failure, under_registry, GUARD, SQUADS, SQUADS_BUILDER, STALE_PROPOSAL,
    };

    use intents_client::json::base58;

    use super::*;

    fn text(logs: &[String]) -> String {
        refusal_text(logs).unwrap()
    }

    #[test]
    fn a_registry_failure_names_the_registrys_error() {
        assert_eq!(
            text(&registry_failure(6040)),
            "The registry refused the plan: The list holds this label for another address (LabelTaken)."
        );
    }

    #[test]
    fn only_the_registrys_own_code_is_out_of_scope() {
        assert_eq!(registry_error(OUT_OF_SCOPE).map(|error| error.name), Some("OutOfScope"));
        assert!(is_out_of_scope(&registry_failure(OUT_OF_SCOPE)));
        assert!(!is_out_of_scope(&registry_failure(6040)));
        assert!(!is_out_of_scope(&under_registry(SQUADS, &[], "custom program error: 0x17a8")));
        assert!(!is_out_of_scope(&[]));
    }

    /// The registry's own line repeats the code of Squads. The registry's error 6007 has another meaning.
    #[test]
    fn a_squads_failure_under_the_registry_gives_the_text_of_squads() {
        let stale = under_registry(SQUADS, &[STALE_PROPOSAL], "custom program error: 0x1777");

        assert_eq!(text(&stale), "Squads refused the plan: Proposal is stale (StaleProposal).");
    }

    #[test]
    fn each_guard_code_gets_a_sentence() {
        let refused = |code: &str| text(&under_registry(GUARD, &[], &format!("custom program error: {code}")));

        assert_eq!(
            refused("0x1"),
            "The bunker's guard refused the plan: this action waits: schedule the same action, then run it once its wait passes; a step that reads an earlier step cannot be scheduled, so send it alone (Delay)."
        );
        assert_eq!(
            refused("0x2"),
            "The bunker's guard refused the plan: this action needs a free cooldown slot, and its earlier cooldown must end first (Cooldown)."
        );
        assert_eq!(
            refused("0x3"),
            "The bunker's guard refused the plan: the transaction spends more than the limit of a token, or a token that has no limit (SpendLimit)."
        );
    }

    #[test]
    fn a_token_failure_names_the_token_programs_error() {
        let refused = |program| text(&under_registry(&base58(program), &[], "custom program error: 0x4"));
        let expected = "The token program refused the plan: the signer does not own the token account, or is not the authority of the mint (OwnerMismatch).";

        assert_eq!(refused(&TOKEN_PROGRAM), expected);
        assert_eq!(refused(&TOKEN_2022_PROGRAM), expected);
    }

    /// The Stake program gives the runtime's own error, not one of its codes, for SOL that is not free.
    #[test]
    fn a_stake_that_is_not_free_yet_gives_the_reason() {
        let reason = "insufficient funds for instruction";
        let stake = under_registry(&base58(&STAKE_PROGRAM), &[], reason);

        assert_eq!(
            text(&stake),
            "The stake program refused the plan: the stake is still active or still unstakes, or the stake account holds less than the amount."
        );
        assert_eq!(
            text(&under_registry(SQUADS, &[], reason)),
            "Squads refused the plan: insufficient funds for instruction."
        );
    }

    #[test]
    fn a_locked_stake_names_the_stake_programs_error() {
        let locked = under_registry(&base58(&STAKE_PROGRAM), &[], "custom program error: 0x1");

        assert_eq!(
            text(&locked),
            "The stake program refused the plan: the lockup of the stake account has not ended (LockupInForce)."
        );
    }

    #[test]
    fn an_unknown_code_names_the_program_and_no_error() {
        let refused =
            under_registry("BunkEknzYbuj2hSwqbLbcpMdF5WuaMqUfQXqmCjqheeC", &[], "custom program error: 0x1798");

        assert_eq!(
            text(&refused),
            "The program BunkEknzYbuj2hSwqbLbcpMdF5WuaMqUfQXqmCjqheeC refused the plan with its error code 6040, and gave no reason."
        );
    }

    #[test]
    fn a_missing_account_gives_plain_words() {
        let refused = under_registry(SQUADS_BUILDER, &[], "instruction requires an initialized account");

        assert_eq!(text(&refused), "The Squads builder refused the plan: an account that it needs does not exist.");
    }

    #[test]
    fn logs_without_proof_give_no_text() {
        assert_eq!(refusal_text(&[]), None);
        assert_eq!(refusal_text(&["Log truncated".to_owned()]), None);
    }
}
