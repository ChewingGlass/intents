//! The errors of the Stake program, worded for the person who signs. The codes and names follow
//! `StakeError` of `solana-stake-interface`, and a test pins the table against it.

use intents_spec::Address;

use crate::error_text::{error_at, text, ErrorText};

/// `Stake11111111111111111111111111111111111111`.
pub const STAKE_PROGRAM: Address = Address([
    6, 161, 216, 23, 145, 55, 84, 42, 152, 52, 55, 189, 254, 42, 122, 178, 85, 127, 83, 92, 138, 120, 114, 43, 104,
    164, 157, 192, 0, 0, 0, 0,
]);

/// Indexed by the error code.
const ERRORS: [ErrorText; 17] = [
    text("NoCreditsToRedeem", "the stake has no rewards to collect"),
    text("LockupInForce", "the lockup of the stake account has not ended"),
    text("AlreadyDeactivated", "the stake account already unstakes, or is unstaked"),
    text("TooSoonToRedelegate", "the stake account can change its validator only once in an epoch"),
    text("InsufficientStake", "the amount is more than the stake"),
    text("MergeTransientStake", "a stake that still activates or unstakes cannot be merged"),
    text("MergeMismatch", "the stake accounts have different authorities, lockups or states"),
    text("CustodianMissing", "the custodian of the lockup is missing"),
    text("CustodianSignatureMissing", "the custodian of the lockup did not sign"),
    text("InsufficientReferenceVotes", "the reference validator voted too little"),
    text("VoteAddressMismatch", "the stake account stakes with another validator"),
    text("MinimumDelinquentEpochsForDeactivationNotMet", "the validator was not offline for enough epochs"),
    text("InsufficientDelegation", "the amount is below the minimum stake"),
    text("RedelegateTransientOrInactiveStake", "only a fully active stake can move to another validator"),
    text("RedelegateToSameVoteAccount", "the stake account already stakes with this validator"),
    text(
        "RedelegatedStakeMustFullyActivateBeforeDeactivationIsPermitted",
        "the moved stake must be fully active before it can unstake",
    ),
    text(
        "EpochRewardsActive",
        "the network pays the rewards of the epoch, and stake accounts cannot change until the payment ends",
    ),
];

pub fn stake_error(code: u32) -> Option<&'static ErrorText> {
    error_at(&ERRORS, 0, code)
}

/// The Stake program reports SOL that is not free with an error of the runtime, not with its own.
pub fn stake_runtime_reason(reason: &str) -> Option<&'static str> {
    (reason == "insufficient funds for instruction")
        .then_some("the stake is still active or still unstakes, or the stake account holds less than the amount")
}

#[cfg(test)]
mod tests {
    use solana_stake_interface::error::StakeError;

    use super::*;

    #[test]
    fn the_address_is_the_stake_programs() {
        assert_eq!(STAKE_PROGRAM.0, solana_stake_interface::program::ID.to_bytes());
    }

    #[test]
    #[allow(clippy::use_debug, reason = "the derived Debug of an error enum writes the variant name")]
    #[allow(clippy::as_conversions, reason = "the discriminant of a fieldless enum is its error code")]
    fn the_table_holds_the_codes_of_the_stake_program() {
        let errors = [
            StakeError::NoCreditsToRedeem,
            StakeError::LockupInForce,
            StakeError::AlreadyDeactivated,
            StakeError::TooSoonToRedelegate,
            StakeError::InsufficientStake,
            StakeError::MergeTransientStake,
            StakeError::MergeMismatch,
            StakeError::CustodianMissing,
            StakeError::CustodianSignatureMissing,
            StakeError::InsufficientReferenceVotes,
            StakeError::VoteAddressMismatch,
            StakeError::MinimumDelinquentEpochsForDeactivationNotMet,
            StakeError::InsufficientDelegation,
            StakeError::RedelegateTransientOrInactiveStake,
            StakeError::RedelegateToSameVoteAccount,
            StakeError::RedelegatedStakeMustFullyActivateBeforeDeactivationIsPermitted,
            StakeError::EpochRewardsActive,
        ];
        assert_eq!(errors.len(), ERRORS.len());

        for error in errors {
            let name = format!("{error:?}");
            let code = error as u32;

            assert_eq!(stake_error(code).map(|text| text.name), Some(name.as_str()), "Stake error {code}");
        }
    }
}
