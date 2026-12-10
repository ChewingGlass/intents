//! The refusals that more than one builder returns. A client reads a refusal by its code, so one
//! precondition has the same code in every builder.

use super::Refusal;

/// A refusal with the same code and message in every builder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Common {
    ZeroAmount,
    ZeroShares,
    InsufficientShares,
    NoSolForWrappedRent,
}

impl Refusal for Common {
    fn code(self) -> &'static str {
        match self {
            Self::ZeroAmount => "zeroAmount",
            Self::ZeroShares => "zeroShares",
            Self::InsufficientShares => "insufficientShares",
            Self::NoSolForWrappedRent => "noSolForWrappedRent",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::ZeroAmount => "the amount is zero",
            Self::ZeroShares => "the share amount is zero",
            Self::InsufficientShares => "the owner holds fewer shares than the share amount",
            Self::NoSolForWrappedRent => {
                "the owner holds too little SOL for the rent of a wrapped SOL account, which the transaction returns"
            }
        }
    }
}

/// The owner holds less than the operation needs. The message of each builder names what it reads.
pub const INSUFFICIENT_BALANCE: &str = "insufficientBalance";

/// The token program of a mint is not one that the builder supports.
pub const UNSUPPORTED_TOKEN_PROGRAM: &str = "unsupportedTokenProgram";

/// The protocol holds less liquidity than the operation needs.
pub const INSUFFICIENT_LIQUIDITY: &str = "insufficientLiquidity";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes_and_messages_are_pinned() {
        let pinned = [
            (Common::ZeroAmount, "zeroAmount", "the amount is zero"),
            (Common::ZeroShares, "zeroShares", "the share amount is zero"),
            (Common::InsufficientShares, "insufficientShares", "the owner holds fewer shares than the share amount"),
            (
                Common::NoSolForWrappedRent,
                "noSolForWrappedRent",
                "the owner holds too little SOL for the rent of a wrapped SOL account, which the transaction returns",
            ),
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }

        assert_eq!(
            [INSUFFICIENT_BALANCE, UNSUPPORTED_TOKEN_PROGRAM, INSUFFICIENT_LIQUIDITY],
            ["insufficientBalance", "unsupportedTokenProgram", "insufficientLiquidity"]
        );
    }
}
