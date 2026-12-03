//! The refusals of the builder: the preconditions that it reads before it builds.

pub use sdp_intents_builder::refusal::finish;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    ZeroAmount,
    NotAVoteAccount,
    NoFreeSeed,
}

impl sdp_intents_builder::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::ZeroAmount => "zeroAmount",
            Self::NotAVoteAccount => "notAVoteAccount",
            Self::NoFreeSeed => "noFreeSeed",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::ZeroAmount => "the amount is zero",
            Self::NotAVoteAccount => "the validator is not a vote account",
            Self::NoFreeSeed => "an account exists at every stake seed of the owner that the builder tries",
        }
    }
}

pub type Stop = sdp_intents_builder::refusal::Stop<Refusal>;
