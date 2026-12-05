use sdp_intents_builder::refusal::common::{self, Common};
pub use sdp_intents_builder::refusal::finish;

/// A precondition that the builder reads from the accounts and that does not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    AssetMismatch,
    ZeroAmount,
    BelowMinimumDeposit,
    DepositCapReached,
    InsufficientBalance,
    SharesBelowMinimum,
    ZeroShares,
    InsufficientShares,
    NoReserves,
    InsufficientLiquidity,
    AmountBelowMinimum,
    ReserveClosed,
    NotWrappedSol,
    NoSolForWrappedRent,
}

impl sdp_intents_builder::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::AssetMismatch => "assetMismatch",
            Self::ZeroAmount => Common::ZeroAmount.code(),
            Self::BelowMinimumDeposit => "belowMinimumDeposit",
            Self::DepositCapReached => "depositCapReached",
            Self::InsufficientBalance => common::INSUFFICIENT_BALANCE,
            Self::SharesBelowMinimum => "sharesBelowMinimum",
            Self::ZeroShares => Common::ZeroShares.code(),
            Self::InsufficientShares => Common::InsufficientShares.code(),
            Self::NoReserves => "noReserves",
            Self::InsufficientLiquidity => common::INSUFFICIENT_LIQUIDITY,
            Self::AmountBelowMinimum => "amountBelowMinimum",
            Self::ReserveClosed => "reserveClosed",
            Self::NotWrappedSol => "notWrappedSol",
            Self::NoSolForWrappedRent => Common::NoSolForWrappedRent.code(),
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::AssetMismatch => "the asset is not the token mint of the vault",
            Self::ZeroAmount => Common::ZeroAmount.message(),
            Self::BelowMinimumDeposit => "the amount is below the minimum deposit of the vault",
            Self::DepositCapReached => "the deposit takes the vault above its deposit cap",
            Self::InsufficientBalance => "the owner holds less of the asset than the amount",
            Self::SharesBelowMinimum => "the vault mints fewer shares than the minimum for this amount",
            Self::ZeroShares => Common::ZeroShares.message(),
            Self::InsufficientShares => Common::InsufficientShares.message(),
            Self::NoReserves => "the vault allocates to no reserve",
            Self::InsufficientLiquidity => "the vault and its reserves hold less liquidity than the withdrawal needs",
            Self::AmountBelowMinimum => "the shares are worth less than the minimum amount",
            Self::ReserveClosed => "klend takes no deposits or withdrawals in this reserve now",
            Self::NotWrappedSol => "the asset is SOL, and the reserve does not hold wrapped SOL",
            Self::NoSolForWrappedRent => Common::NoSolForWrappedRent.message(),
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
            (Refusal::AssetMismatch, "assetMismatch", "the asset is not the token mint of the vault"),
            (Refusal::ZeroAmount, "zeroAmount", "the amount is zero"),
            (
                Refusal::BelowMinimumDeposit,
                "belowMinimumDeposit",
                "the amount is below the minimum deposit of the vault",
            ),
            (Refusal::DepositCapReached, "depositCapReached", "the deposit takes the vault above its deposit cap"),
            (Refusal::InsufficientBalance, "insufficientBalance", "the owner holds less of the asset than the amount"),
            (
                Refusal::SharesBelowMinimum,
                "sharesBelowMinimum",
                "the vault mints fewer shares than the minimum for this amount",
            ),
            (Refusal::ZeroShares, "zeroShares", "the share amount is zero"),
            (Refusal::InsufficientShares, "insufficientShares", "the owner holds fewer shares than the share amount"),
            (Refusal::NoReserves, "noReserves", "the vault allocates to no reserve"),
            (
                Refusal::InsufficientLiquidity,
                "insufficientLiquidity",
                "the vault and its reserves hold less liquidity than the withdrawal needs",
            ),
            (Refusal::AmountBelowMinimum, "amountBelowMinimum", "the shares are worth less than the minimum amount"),
            (Refusal::ReserveClosed, "reserveClosed", "klend takes no deposits or withdrawals in this reserve now"),
            (Refusal::NotWrappedSol, "notWrappedSol", "the asset is SOL, and the reserve does not hold wrapped SOL"),
            (
                Refusal::NoSolForWrappedRent,
                "noSolForWrappedRent",
                "the owner holds too little SOL for the rent of a wrapped SOL account, which the transaction returns",
            ),
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }
    }
}
