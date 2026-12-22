use intents_builder::refusal::common::{self, Common};
pub use intents_builder::refusal::finish;
use intents_builder::refusal::{refused, RefusalText};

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

impl intents_builder::refusal::Refusal for Refusal {
    fn text(self) -> RefusalText {
        match self {
            Self::AssetMismatch => refused("assetMismatch", "the asset is not the token mint of the vault"),
            Self::ZeroAmount => Common::ZeroAmount.text(),
            Self::BelowMinimumDeposit => {
                refused("belowMinimumDeposit", "the amount is below the minimum deposit of the vault")
            }
            Self::DepositCapReached => {
                refused("depositCapReached", "the deposit takes the vault above its deposit cap")
            }
            Self::InsufficientBalance => {
                refused(common::INSUFFICIENT_BALANCE, "the owner holds less of the asset than the amount")
            }
            Self::SharesBelowMinimum => {
                refused("sharesBelowMinimum", "the vault mints fewer shares than the minimum for this amount")
            }
            Self::ZeroShares => Common::ZeroShares.text(),
            Self::InsufficientShares => Common::InsufficientShares.text(),
            Self::NoReserves => refused("noReserves", "the vault allocates to no reserve"),
            Self::InsufficientLiquidity => refused(
                common::INSUFFICIENT_LIQUIDITY,
                "the vault and its reserves hold less liquidity than the withdrawal needs",
            ),
            Self::AmountBelowMinimum => {
                refused("amountBelowMinimum", "the shares are worth less than the minimum amount")
            }
            Self::ReserveClosed => {
                refused("reserveClosed", "klend takes no deposits or withdrawals in this reserve now")
            }
            Self::NotWrappedSol => {
                refused("notWrappedSol", "the asset is SOL, and the reserve does not hold wrapped SOL")
            }
            Self::NoSolForWrappedRent => Common::NoSolForWrappedRent.text(),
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
            (Refusal::AssetMismatch, "assetMismatch"),
            (Refusal::ZeroAmount, "zeroAmount"),
            (Refusal::BelowMinimumDeposit, "belowMinimumDeposit"),
            (Refusal::DepositCapReached, "depositCapReached"),
            (Refusal::InsufficientBalance, "insufficientBalance"),
            (Refusal::SharesBelowMinimum, "sharesBelowMinimum"),
            (Refusal::ZeroShares, "zeroShares"),
            (Refusal::InsufficientShares, "insufficientShares"),
            (Refusal::NoReserves, "noReserves"),
            (Refusal::InsufficientLiquidity, "insufficientLiquidity"),
            (Refusal::AmountBelowMinimum, "amountBelowMinimum"),
            (Refusal::ReserveClosed, "reserveClosed"),
            (Refusal::NotWrappedSol, "notWrappedSol"),
            (Refusal::NoSolForWrappedRent, "noSolForWrappedRent"),
        ];

        for (refusal, code) in pinned {
            assert_eq!(refusal.text().code, code);
        }
    }
}
