//! The refusals of the builder: the preconditions that it reads before it builds.

use intents_builder::refusal::common::{self, Common};
use intents_builder::refusal::{refused, RefusalText};

/// Why a build stops before it returns instructions.
pub type Stop = intents_builder::refusal::Stop<Refusal>;

/// A precondition that does not hold, as the builder returns it in `Refused`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    ZeroAmount,
    InvalidSquares,
    RoundClosed,
    AutomationActive,
    AlreadyDeployed,
    MaxSpendExceeded,
    InsufficientSol,
    InsufficientOre,
    NotAStake,
}

impl intents_builder::refusal::Refusal for Refusal {
    fn text(self) -> RefusalText {
        match self {
            Self::ZeroAmount => Common::ZeroAmount.text(),
            Self::InvalidSquares => {
                refused("invalidSquares", "the squares are empty, repeat a square, or name a square above 24")
            }
            Self::RoundClosed => {
                refused("roundClosed", "the current round takes no deploys until ORE resets the board")
            }
            Self::AutomationActive => refused(
                "automationActive",
                "the owner has an ORE automation, which sets the amount and the squares of a deploy",
            ),
            Self::AlreadyDeployed => refused(
                "alreadyDeployed",
                "the owner deployed on a square of the request in this round, and ORE skips that square",
            ),
            Self::MaxSpendExceeded => {
                refused("maxSpendExceeded", "the deploy, its fees, and its rent cost more than maxSpend")
            }
            Self::InsufficientSol => {
                refused(common::INSUFFICIENT_BALANCE, "the owner holds less SOL than the deploy costs")
            }
            Self::InsufficientOre => refused(common::INSUFFICIENT_BALANCE, "the owner holds less ORE than the amount"),
            Self::NotAStake => refused("notAStake", "the stake account is not an ORE Stake account of the owner"),
        }
    }
}

#[cfg(test)]
mod tests {
    use intents_builder::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_are_pinned() {
        let pinned = [
            (Refusal::ZeroAmount, "zeroAmount"),
            (Refusal::InvalidSquares, "invalidSquares"),
            (Refusal::RoundClosed, "roundClosed"),
            (Refusal::AutomationActive, "automationActive"),
            (Refusal::AlreadyDeployed, "alreadyDeployed"),
            (Refusal::MaxSpendExceeded, "maxSpendExceeded"),
            (Refusal::InsufficientSol, "insufficientBalance"),
            (Refusal::InsufficientOre, "insufficientBalance"),
            (Refusal::NotAStake, "notAStake"),
        ];

        for (refusal, code) in pinned {
            assert_eq!(refusal.text().code, code);
        }
    }
}
