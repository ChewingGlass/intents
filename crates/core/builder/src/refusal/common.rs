//! The refusals that more than one builder returns. A client reads a refusal by its code, so one
//! precondition has the same code in every builder.

use super::{refused, RefusalText, Refuses};

/// A refusal with the same code and message in every builder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Common {
    ZeroAmount,
    ZeroShares,
    InsufficientShares,
    NoSolForWrappedRent,
    UnsupportedMint,
}

impl Common {
    pub const ALL: [Self; 4] =
        [Self::ZeroAmount, Self::ZeroShares, Self::InsufficientShares, Self::NoSolForWrappedRent];
}

impl Refuses for Common {
    fn text(self) -> RefusalText {
        match self {
            Self::ZeroAmount => refused("zeroAmount", "the amount is zero"),
            Self::ZeroShares => refused("zeroShares", "the share amount is zero"),
            Self::InsufficientShares => {
                refused("insufficientShares", "the owner holds fewer shares than the share amount")
            }
            Self::NoSolForWrappedRent => refused(
                "noSolForWrappedRent",
                "the owner holds too little SOL for the rent of a wrapped SOL account, which the transaction returns",
            ),
            Self::UnsupportedMint => refused(
                "unsupportedMint",
                "a Token-2022 mint has a transfer hook, freezes new accounts, or has an extension that the builder does not handle",
            ),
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
    fn the_codes_are_pinned() {
        let pinned = [
            (Common::ZeroAmount, "zeroAmount"),
            (Common::ZeroShares, "zeroShares"),
            (Common::InsufficientShares, "insufficientShares"),
            (Common::NoSolForWrappedRent, "noSolForWrappedRent"),
            (Common::UnsupportedMint, "unsupportedMint"),
        ];

        for (refusal, code) in pinned {
            assert_eq!(refusal.text().code, code);
        }

        assert_eq!(
            [INSUFFICIENT_BALANCE, UNSUPPORTED_TOKEN_PROGRAM, INSUFFICIENT_LIQUIDITY],
            ["insufficientBalance", "unsupportedTokenProgram", "insufficientLiquidity"]
        );
    }
}
