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
    WrappedSolAccountExists,
}

impl sdp_intents_builder::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::NoPool => "noPool",
            Self::NotAWhirlpool => "notAWhirlpool",
            Self::MintsNotInPool => "mintsNotInPool",
            Self::UnsupportedTokenProgram => "unsupportedTokenProgram",
            Self::ZeroAmount => "zeroAmount",
            Self::InsufficientBalance => "insufficientBalance",
            Self::NoWrappedSolSide => "noWrappedSolSide",
            Self::NoSolForWrappedRent => "noSolForWrappedRent",
            Self::WrappedSolAccountExists => "wrappedSolAccountExists",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::NoPool => "an Orca swap needs the pool to trade in",
            Self::NotAWhirlpool => "the pool is not an Orca Whirlpool",
            Self::MintsNotInPool => "the input and output mints are not the two mints of the pool",
            Self::UnsupportedTokenProgram => "a mint is not a mint of SPL Token or Token-2022",
            Self::ZeroAmount => "the amount is zero",
            Self::InsufficientBalance => "the owner holds less of the input mint than the amount",
            Self::NoWrappedSolSide => "the swap trades SOL, and the pool has no wrapped SOL side",
            Self::NoSolForWrappedRent => {
                "the owner holds too little SOL for the rent of a wrapped SOL account, which the transaction returns"
            }
            Self::WrappedSolAccountExists => {
                "the owner has a wrapped SOL account, which the build does not close, so ask for wrapped SOL"
            }
        }
    }
}

pub type Stop = sdp_intents_builder::refusal::Stop<Refusal>;
