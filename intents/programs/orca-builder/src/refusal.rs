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
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }
    }
}
