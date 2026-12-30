//! The errors of the scope guard and the Squads builder by their codes, worded for the person who
//! signs. Neither program logs its own text. Tests pin each table against the source of its program.

use solana_address::Address as Pubkey;

use intents_spec::Address;

use crate::error_text::{error_at, text, ErrorText};

const fn program(text: &'static str) -> Address {
    Address(Pubkey::from_str_const(text).to_bytes())
}

pub const SCOPE_GUARD: Address = program("3tjNFiqSj6MxhKw7vPn8hxkj6z5y4R2VvrfTNpMi42Tm");
pub const SQUADS_BUILDER: Address = program("Sqbdxhm8iPDKepzu9rwNCFLevBeZjB1oSDZhFouLYBr");

/// Anchor numbers `GuardError` in order from 1.
const FIRST_GUARD_CODE: u32 = 1;
const GUARD_ERRORS: [ErrorText; 29] = [
    text(
        "Delay",
        "this action waits: schedule the same action, then run it once its wait passes; a step that reads an earlier step cannot be scheduled, so send it alone",
    ),
    text("Cooldown", "this action needs a free cooldown slot, and its earlier cooldown must end first"),
    text("SpendLimit", "the transaction spends more than the limit of a token, or a token that has no limit"),
    text("NotScopeAuthority", "only the scope authority can make this change"),
    text("WrongScope", "an account belongs to another scope"),
    text("WrongWallet", "an account belongs to another wallet"),
    text("WrongTrackedAccounts", "the tracked accounts are not the accounts that the plan names"),
    text("WrongVersion", "the guard's config or counter is from another version of the guard"),
    text("BadConfig", "the guard config is not valid"),
    text("BadScope", "the scope account is not valid"),
    text("CallOpen", "an earlier guarded call is still open"),
    text("NoCallOpen", "no guarded call is open"),
    text("CallDiffers", "the guarded call changed between its two checks"),
    text("ScopeLocked", "the scope's lock refuses this guard config"),
    text("BadSchedule", "the schedule must state one action"),
    text("AlreadyScheduled", "this action is already scheduled, so run it once its wait passes, or cancel it"),
    text("NotCanceller", "only the scope authority or the wallet itself can cancel a scheduled action"),
    text("NotScheduled", "no schedule of this action waits, so there is nothing to cancel"),
    text("BadHolding", "the guard cannot read a tracked account"),
    text("NoRule", "the guard config holds no rule for that token or action"),
    text("NoSolCap", "a guard that blocks tokens without a cap needs a cap on SOL"),
    text("SolCapTooLow", "the SOL cap must be an amount of at least 0.01 SOL"),
    text("WrappedSolCap", "cap SOL itself, because the guard counts wrapped SOL as SOL"),
    text("TimingTooLong", "a delay or a cooldown must be shorter than 30 days"),
    text("DelayedSchedule", "guard.schedule cannot have a delay"),
    text("TimedGuardRemoval", "scope.removeGuard cannot have a delay or a cooldown"),
    text("TimedDefence", "an action that only cancels or tightens cannot have a delay or a cooldown"),
    text(
        "ScheduledBeforeDelay",
        "this action was scheduled before its wait was set or made longer, so cancel it and schedule it again",
    ),
    text("SchedulesFull", "this bunker has the most waiting actions it can hold, so run or cancel one first"),
];

/// Anchor's first custom error code.
const FIRST_REVIEW_CODE: u32 = 6000;
const REVIEW_ERRORS: [ErrorText; 2] = [
    text("NotActive", "the proposal does not take votes"),
    text("OutOfOrder", "the part does not start after the last transaction that the member reviewed"),
];

pub fn guard_error(code: u32) -> Option<&'static ErrorText> {
    error_at(&GUARD_ERRORS, FIRST_GUARD_CODE, code)
}

pub fn review_error(code: u32) -> Option<&'static ErrorText> {
    error_at(&REVIEW_ERRORS, FIRST_REVIEW_CODE, code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The variants of the enum `name` in the Rust source `source`, in their order.
    fn variants(source: &str, name: &str) -> Vec<String> {
        syn::parse_file(source)
            .unwrap()
            .items
            .into_iter()
            .filter_map(|item| if let syn::Item::Enum(errors) = item { Some(errors) } else { None })
            .find(|errors| errors.ident == name)
            .unwrap()
            .variants
            .iter()
            .map(|variant| variant.ident.to_string())
            .collect()
    }

    fn names(errors: &[ErrorText]) -> Vec<&str> {
        errors.iter().map(|error| error.name).collect()
    }

    #[test]
    fn the_guard_table_holds_each_code_of_the_program() {
        let source = include_str!("../../../programs/core/scope-guard/src/error.rs");

        assert_eq!(names(&GUARD_ERRORS), variants(source, "GuardError"));
        assert!(source.contains(&format!("#[error_code(offset = {FIRST_GUARD_CODE})]")));
    }

    /// Anchor numbers `ReviewError` in order, so its names pin the codes.
    #[test]
    fn the_review_table_holds_each_code_of_the_program() {
        let source = include_str!("../../../programs/builders/squads-builder/src/review.rs");

        assert_eq!(names(&REVIEW_ERRORS), variants(source, "ReviewError"));
    }
}
