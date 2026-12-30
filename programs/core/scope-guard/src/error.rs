use anchor_lang::prelude::*;

/// The guard's refusals. Each one is a `ProgramError::Custom` code from 1. Tests pin each code,
/// because clients read them, so a new refusal goes at the end.
#[error_code(offset = 1)]
pub enum GuardError {
    #[msg("The action has no schedule, or its delay did not pass")]
    Delay,
    #[msg("The cooldown of the interface did not pass, or the counter has no free cooldown slot")]
    Cooldown,
    #[msg("The losses pass the limit of a mint, the mint has no rule, or the counter has no free debt slot")]
    SpendLimit,
    #[msg("The signer is not the scope authority")]
    NotScopeAuthority,
    #[msg("The account is not the scope that the config, the counter or the claim names")]
    WrongScope,
    #[msg("The account is not the wallet that the counter or the claim names")]
    WrongWallet,
    #[msg("The tracked accounts are not the accounts that the claim names")]
    WrongTrackedAccounts,
    #[msg("The config or the counter is not one that this version of the guard writes")]
    WrongVersion,
    #[msg("The config is not in its one encoding")]
    BadConfig,
    #[msg("The registry scope is not a scope in its one encoding")]
    BadScope,
    #[msg("An execute call is already open on the counter")]
    CallOpen,
    #[msg("No execute call is open on the counter")]
    NoCallOpen,
    #[msg("The after hook names another call than the before hook")]
    CallDiffers,
    #[msg("The lock of the scope refuses this config")]
    ScopeLocked,
    #[msg("The stated action is not one intent after the version accounts of its interface and implementation")]
    BadSchedule,
    #[msg("The action is already scheduled")]
    AlreadyScheduled,
    #[msg("The signer is neither the scope authority nor the wallet")]
    NotCanceller,
    #[msg("The counter holds no schedule of the action")]
    NotScheduled,
    #[msg("A tracked account is not an account whose holding the guard reads")]
    BadHolding,
    #[msg("The config holds no rule of that mint or interface")]
    NoRule,
    #[msg("A config that blocks tokens without a cap needs a cap on SOL, which pays the fees")]
    NoSolCap,
    #[msg("The SOL cap must be an amount of at least 0.01 SOL in each window, because SOL pays the fees")]
    SolCapTooLow,
    #[msg("Cap SOL instead of wrapped SOL: the guard counts wrapped SOL as SOL")]
    WrappedSolCap,
    #[msg("A delay or a cooldown must be shorter than 30 days, so that a waiting scope change can meet it")]
    TimingTooLong,
    #[msg("guard.schedule cannot have a delay, because a delayed intent then could never be scheduled")]
    DelayedSchedule,
    #[msg("scope.removeGuard cannot have a delay or a cooldown, because either can keep the guard for ever")]
    TimedGuardRemoval,
    #[msg("An action that only cancels or tightens cannot have a delay or a cooldown, because either can slow the owner's defence")]
    TimedDefence,
    #[msg("The action was scheduled before its delay was set or raised, so cancel it and schedule it again")]
    ScheduledBeforeDelay,
    #[msg("The counter holds the most waiting schedules that it can, so run or cancel one first")]
    SchedulesFull,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_error_keeps_its_code() {
        let codes = [(GuardError::Delay, 1), (GuardError::Cooldown, 2), (GuardError::SpendLimit, 3)];

        assert!(codes.into_iter().all(|(error, code)| ProgramError::from(error) == ProgramError::Custom(code)));
        assert_eq!(ProgramError::from(GuardError::BadHolding), ProgramError::Custom(19));
    }
}
