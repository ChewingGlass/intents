use intents_builder::refusal::common::{self, Common};
pub use intents_builder::refusal::finish;
use intents_builder::refusal::{refused, RefusalText};

/// A precondition that the builder reads from the accounts and that does not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoPool,
    NotAWhirlpool,
    MintsNotInPool,
    UnsupportedTokenProgram,
    ZeroAmount,
    InsufficientBalance,
    NoWrappedSolSide,
    NoSolForWrappedRent,
    PriceLeftTickWindow,
    NotAPosition,
    PositionExists,
    InvertedRange,
    PriceOutsideTicks,
    EmptyRange,
    AmountsTooSmall,
    NotPositionOwner,
    PositionNotEmpty,
    ShareOutOfRange,
    SlippageOutOfRange,
    NothingToRemove,
    UnprintablePrice,
}

impl intents_builder::refusal::Refusal for Refusal {
    fn text(self) -> RefusalText {
        match self {
            Self::NoPool => refused("noPool", "an Orca swap needs the pool to trade in"),
            Self::NotAWhirlpool => refused("notAWhirlpool", "the pool is not an Orca Whirlpool"),
            Self::MintsNotInPool => {
                refused("mintsNotInPool", "the input and output mints are not the two mints of the pool")
            }
            Self::UnsupportedTokenProgram => {
                refused(common::UNSUPPORTED_TOKEN_PROGRAM, "a mint is not a mint of SPL Token or Token-2022")
            }
            Self::ZeroAmount => Common::ZeroAmount.text(),
            Self::InsufficientBalance => {
                refused(common::INSUFFICIENT_BALANCE, "the owner holds less of the input mint than the amount")
            }
            Self::NoWrappedSolSide => {
                refused("noWrappedSolSide", "the swap trades SOL, and the pool has no wrapped SOL side")
            }
            Self::NoSolForWrappedRent => Common::NoSolForWrappedRent.text(),
            Self::PriceLeftTickWindow => {
                refused("priceLeftTickWindow", "the pool's price moved more than one tick array since the plan")
            }
            Self::NotAPosition => refused("notAPosition", "the position is not the mint of an Orca Whirlpool position"),
            Self::PositionExists => refused("positionExists", "an account exists at the new position mint"),
            Self::InvertedRange => refused("invertedRange", "the lower price is not below the upper price"),
            Self::PriceOutsideTicks => {
                refused("priceOutsideTicks", "a price is outside the prices that the pool's ticks reach")
            }
            Self::EmptyRange => refused("emptyRange", "both prices round to the same tick of the pool's tick spacing"),
            Self::AmountsTooSmall => {
                refused("amountsTooSmall", "the maximum amounts buy no liquidity in the range at the pool's price")
            }
            Self::NotPositionOwner => refused("notPositionOwner", "the owner does not hold the position token"),
            Self::PositionNotEmpty => {
                refused("positionNotEmpty", "the position still holds liquidity, fees or rewards")
            }
            Self::ShareOutOfRange => refused("shareOutOfRange", "the share is not between 1 and 10000 bps"),
            Self::SlippageOutOfRange => refused("slippageOutOfRange", "the slippage is above 10000 bps"),
            Self::NothingToRemove => refused("nothingToRemove", "the share of the position's liquidity is zero"),
            Self::UnprintablePrice => refused(
                "unprintablePrice",
                "the pool's price of one token A is below one base unit of token B, or does not fit in an amount",
            ),
        }
    }
}

pub type Stop = intents_builder::refusal::Stop<Refusal>;

#[cfg(test)]
mod tests {
    use intents_builder::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_are_pinned() {
        let pinned = [
            (Refusal::NoPool, "noPool"),
            (Refusal::NotAWhirlpool, "notAWhirlpool"),
            (Refusal::MintsNotInPool, "mintsNotInPool"),
            (Refusal::UnsupportedTokenProgram, "unsupportedTokenProgram"),
            (Refusal::ZeroAmount, "zeroAmount"),
            (Refusal::InsufficientBalance, "insufficientBalance"),
            (Refusal::NoWrappedSolSide, "noWrappedSolSide"),
            (Refusal::NoSolForWrappedRent, "noSolForWrappedRent"),
            (Refusal::PriceLeftTickWindow, "priceLeftTickWindow"),
            (Refusal::NotAPosition, "notAPosition"),
            (Refusal::PositionExists, "positionExists"),
            (Refusal::InvertedRange, "invertedRange"),
            (Refusal::PriceOutsideTicks, "priceOutsideTicks"),
            (Refusal::EmptyRange, "emptyRange"),
            (Refusal::AmountsTooSmall, "amountsTooSmall"),
            (Refusal::NotPositionOwner, "notPositionOwner"),
            (Refusal::PositionNotEmpty, "positionNotEmpty"),
            (Refusal::ShareOutOfRange, "shareOutOfRange"),
            (Refusal::SlippageOutOfRange, "slippageOutOfRange"),
            (Refusal::NothingToRemove, "nothingToRemove"),
            (Refusal::UnprintablePrice, "unprintablePrice"),
        ];

        for (refusal, code) in pinned {
            assert_eq!(refusal.text().code, code);
        }
    }
}
