use sdp_intents_builder::refusal::common::{self, Common};
pub use sdp_intents_builder::refusal::finish;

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
}

impl sdp_intents_builder::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::NoPool => "noPool",
            Self::NotAWhirlpool => "notAWhirlpool",
            Self::MintsNotInPool => "mintsNotInPool",
            Self::UnsupportedTokenProgram => common::UNSUPPORTED_TOKEN_PROGRAM,
            Self::ZeroAmount => Common::ZeroAmount.code(),
            Self::InsufficientBalance => common::INSUFFICIENT_BALANCE,
            Self::NoWrappedSolSide => "noWrappedSolSide",
            Self::NoSolForWrappedRent => Common::NoSolForWrappedRent.code(),
            Self::PriceLeftTickWindow => "priceLeftTickWindow",
            Self::NotAPosition => "notAPosition",
            Self::PositionExists => "positionExists",
            Self::InvertedRange => "invertedRange",
            Self::PriceOutsideTicks => "priceOutsideTicks",
            Self::EmptyRange => "emptyRange",
            Self::AmountsTooSmall => "amountsTooSmall",
            Self::NotPositionOwner => "notPositionOwner",
            Self::PositionNotEmpty => "positionNotEmpty",
            Self::ShareOutOfRange => "shareOutOfRange",
            Self::SlippageOutOfRange => "slippageOutOfRange",
            Self::NothingToRemove => "nothingToRemove",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::NoPool => "an Orca swap needs the pool to trade in",
            Self::NotAWhirlpool => "the pool is not an Orca Whirlpool",
            Self::MintsNotInPool => "the input and output mints are not the two mints of the pool",
            Self::UnsupportedTokenProgram => "a mint is not a mint of SPL Token or Token-2022",
            Self::ZeroAmount => Common::ZeroAmount.message(),
            Self::InsufficientBalance => "the owner holds less of the input mint than the amount",
            Self::NoWrappedSolSide => "the swap trades SOL, and the pool has no wrapped SOL side",
            Self::NoSolForWrappedRent => Common::NoSolForWrappedRent.message(),
            Self::PriceLeftTickWindow => "the pool's price moved more than one tick array since the plan",
            Self::NotAPosition => "the position is not the mint of an Orca Whirlpool position",
            Self::PositionExists => "an account exists at the new position mint",
            Self::InvertedRange => "the lower price is not below the upper price",
            Self::PriceOutsideTicks => "a price is outside the prices that the pool's ticks reach",
            Self::EmptyRange => "both prices round to the same tick of the pool's tick spacing",
            Self::AmountsTooSmall => "the maximum amounts buy no liquidity in the range at the pool's price",
            Self::NotPositionOwner => "the owner does not hold the position token",
            Self::PositionNotEmpty => "the position still holds liquidity, fees or rewards",
            Self::ShareOutOfRange => "the share is not between 1 and 10000 bps",
            Self::SlippageOutOfRange => "the slippage is above 10000 bps",
            Self::NothingToRemove => "the share of the position's liquidity is zero",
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
            (Refusal::NoPool, "noPool", "an Orca swap needs the pool to trade in"),
            (Refusal::NotAWhirlpool, "notAWhirlpool", "the pool is not an Orca Whirlpool"),
            (Refusal::MintsNotInPool, "mintsNotInPool", "the input and output mints are not the two mints of the pool"),
            (
                Refusal::UnsupportedTokenProgram,
                "unsupportedTokenProgram",
                "a mint is not a mint of SPL Token or Token-2022",
            ),
            (Refusal::ZeroAmount, "zeroAmount", "the amount is zero"),
            (
                Refusal::InsufficientBalance,
                "insufficientBalance",
                "the owner holds less of the input mint than the amount",
            ),
            (
                Refusal::NoWrappedSolSide,
                "noWrappedSolSide",
                "the swap trades SOL, and the pool has no wrapped SOL side",
            ),
            (
                Refusal::NoSolForWrappedRent,
                "noSolForWrappedRent",
                "the owner holds too little SOL for the rent of a wrapped SOL account, which the transaction returns",
            ),
            (
                Refusal::PriceLeftTickWindow,
                "priceLeftTickWindow",
                "the pool's price moved more than one tick array since the plan",
            ),
            (Refusal::NotAPosition, "notAPosition", "the position is not the mint of an Orca Whirlpool position"),
            (Refusal::PositionExists, "positionExists", "an account exists at the new position mint"),
            (Refusal::InvertedRange, "invertedRange", "the lower price is not below the upper price"),
            (
                Refusal::PriceOutsideTicks,
                "priceOutsideTicks",
                "a price is outside the prices that the pool's ticks reach",
            ),
            (Refusal::EmptyRange, "emptyRange", "both prices round to the same tick of the pool's tick spacing"),
            (
                Refusal::AmountsTooSmall,
                "amountsTooSmall",
                "the maximum amounts buy no liquidity in the range at the pool's price",
            ),
            (Refusal::NotPositionOwner, "notPositionOwner", "the owner does not hold the position token"),
            (Refusal::PositionNotEmpty, "positionNotEmpty", "the position still holds liquidity, fees or rewards"),
            (Refusal::ShareOutOfRange, "shareOutOfRange", "the share is not between 1 and 10000 bps"),
            (Refusal::SlippageOutOfRange, "slippageOutOfRange", "the slippage is above 10000 bps"),
            (Refusal::NothingToRemove, "nothingToRemove", "the share of the position's liquidity is zero"),
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }
    }
}
