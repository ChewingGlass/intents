//! The refusals of the builder: the preconditions that it reads before it builds.

use sdp_intents_builder::refusal::common::Common;
pub use sdp_intents_builder::refusal::finish;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    ZeroAmount,
    NotAVoteAccount,
    NoFreeSeed,
    PoolUpdateTooLarge,
}

impl sdp_intents_builder::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::ZeroAmount => Common::ZeroAmount.code(),
            Self::NotAVoteAccount => "notAVoteAccount",
            Self::NoFreeSeed => "noFreeSeed",
            Self::PoolUpdateTooLarge => "poolUpdateTooLarge",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::ZeroAmount => Common::ZeroAmount.message(),
            Self::NotAVoteAccount => "the validator is not a vote account",
            Self::NoFreeSeed => "an account exists at every stake seed of the owner that the builder tries",
            Self::PoolUpdateTooLarge => {
                "the stake pool's epoch update is due, and it names more stake accounts than one transaction holds"
            }
        }
    }
}

pub type Stop = sdp_intents_builder::refusal::Stop<Refusal>;

#[cfg(test)]
mod tests {
    use sdp_intents_builder::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_and_messages_are_pinned() {
        let pinned = [
            (Refusal::ZeroAmount, "zeroAmount", "the amount is zero"),
            (Refusal::NotAVoteAccount, "notAVoteAccount", "the validator is not a vote account"),
            (
                Refusal::NoFreeSeed,
                "noFreeSeed",
                "an account exists at every stake seed of the owner that the builder tries",
            ),
            (
                Refusal::PoolUpdateTooLarge,
                "poolUpdateTooLarge",
                "the stake pool's epoch update is due, and it names more stake accounts than one transaction holds",
            ),
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }
    }
}
