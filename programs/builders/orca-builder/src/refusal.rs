use intents_builder::refusal::common::{self, Common};
pub use intents_builder::refusal::finish;
use intents_builder::wrapped_sol::Shortfall;

intents_builder::refusals! {
    /// A precondition that the builder reads from the accounts and that does not hold.
    pub enum Refusal {
        NoPool => ("noPool", "an Orca swap needs the pool to trade in"),
        NotAWhirlpool => ("notAWhirlpool", "the pool is not an Orca Whirlpool"),
        MintsNotInPool => ("mintsNotInPool", "the input and output mints are not the two mints of the pool"),
        UnsupportedTokenProgram => (
            common::UNSUPPORTED_TOKEN_PROGRAM,
            "a mint is not a mint of SPL Token or Token-2022",
        ),
        InsufficientBalance => (common::INSUFFICIENT_BALANCE, "the owner holds less of the input mint than the amount"),
        NoWrappedSolSide => ("noWrappedSolSide", "the swap trades SOL, and the pool has no wrapped SOL side"),
        PriceLeftTickWindow => (
            "priceLeftTickWindow",
            "the pool's price moved more than one tick array since the plan",
        ),
        NotAPosition => ("notAPosition", "the position is not the mint of an Orca Whirlpool position"),
        PositionExists => ("positionExists", "an account exists at the new position mint"),
        InvertedRange => ("invertedRange", "the lower price is not below the upper price"),
        PriceOutsideTicks => ("priceOutsideTicks", "a price is outside the prices that the pool's ticks reach"),
        EmptyRange => ("emptyRange", "both prices round to the same tick of the pool's tick spacing"),
        AmountsTooSmall => ("amountsTooSmall", "the maximum amounts buy no liquidity in the range at the pool's price"),
        NotPositionOwner => ("notPositionOwner", "the owner does not hold the position token"),
        PositionNotEmpty => ("positionNotEmpty", "the position still holds liquidity, fees or rewards"),
        ShareOutOfRange => ("shareOutOfRange", "the share is not between 1 and 10000 bps"),
        SlippageOutOfRange => ("slippageOutOfRange", "the slippage is above 10000 bps"),
        NothingToRemove => ("nothingToRemove", "the share of the position's liquidity is zero"),
        UnprintablePrice => (
            "unprintablePrice",
            "the pool's price of one token A is below one base unit of token B, or does not fit in an amount",
        ),
    }
}

impl From<Shortfall> for Refusal {
    fn from(shortfall: Shortfall) -> Self {
        match shortfall {
            Shortfall::Balance => Self::InsufficientBalance,
            Shortfall::WrappedRent => Self::Common(Common::NoSolForWrappedRent),
        }
    }
}
