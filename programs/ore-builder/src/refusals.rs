//! The refusals of the builder: the preconditions that it reads before it builds.

use sdp_intents_builder::refusal::common::{self, Common};

/// A precondition that does not hold, as the builder returns it in `Refused`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    ZeroAmount,
    InvalidSquares,
    NotTheBoard,
    RoundClosed,
    AutomationActive,
    NotAMiner,
    AlreadyDeployed,
    MaxSpendExceeded,
    InsufficientSol,
    InsufficientOre,
    NotAStake,
}

impl sdp_intents_builder::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::ZeroAmount => Common::ZeroAmount.code(),
            Self::InvalidSquares => "invalidSquares",
            Self::NotTheBoard => "notTheBoard",
            Self::RoundClosed => "roundClosed",
            Self::AutomationActive => "automationActive",
            Self::NotAMiner => "notAMiner",
            Self::AlreadyDeployed => "alreadyDeployed",
            Self::MaxSpendExceeded => "maxSpendExceeded",
            Self::InsufficientSol | Self::InsufficientOre => common::INSUFFICIENT_BALANCE,
            Self::NotAStake => "notAStake",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::ZeroAmount => Common::ZeroAmount.message(),
            Self::InvalidSquares => "the squares are empty, repeat a square, or name a square above 24",
            Self::NotTheBoard => "the board is not the ORE board",
            Self::RoundClosed => "the current round takes no deploys until ORE resets the board",
            Self::AutomationActive => {
                "the owner has an ORE automation, which sets the amount and the squares of a deploy"
            }
            Self::NotAMiner => "the miner account is not an ORE miner",
            Self::AlreadyDeployed => {
                "the owner deployed on a square of the request in this round, and ORE skips that square"
            }
            Self::MaxSpendExceeded => "the deploy, its fees, and its rent cost more than maxSpend",
            Self::InsufficientSol => "the owner holds less SOL than the deploy costs",
            Self::InsufficientOre => "the owner holds less ORE than the amount",
            Self::NotAStake => "the stake account is not an ORE Stake account of the owner",
        }
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_builder::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_and_messages_are_pinned() {
        let pinned = [
            (Refusal::ZeroAmount, "zeroAmount", "the amount is zero"),
            (
                Refusal::InvalidSquares,
                "invalidSquares",
                "the squares are empty, repeat a square, or name a square above 24",
            ),
            (Refusal::NotTheBoard, "notTheBoard", "the board is not the ORE board"),
            (Refusal::RoundClosed, "roundClosed", "the current round takes no deploys until ORE resets the board"),
            (
                Refusal::AutomationActive,
                "automationActive",
                "the owner has an ORE automation, which sets the amount and the squares of a deploy",
            ),
            (Refusal::NotAMiner, "notAMiner", "the miner account is not an ORE miner"),
            (
                Refusal::AlreadyDeployed,
                "alreadyDeployed",
                "the owner deployed on a square of the request in this round, and ORE skips that square",
            ),
            (
                Refusal::MaxSpendExceeded,
                "maxSpendExceeded",
                "the deploy, its fees, and its rent cost more than maxSpend",
            ),
            (Refusal::InsufficientSol, "insufficientBalance", "the owner holds less SOL than the deploy costs"),
            (Refusal::InsufficientOre, "insufficientBalance", "the owner holds less ORE than the amount"),
            (Refusal::NotAStake, "notAStake", "the stake account is not an ORE Stake account of the owner"),
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }
    }
}
