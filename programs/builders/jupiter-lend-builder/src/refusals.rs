//! The refusals of the builder: the preconditions that it reads before it builds.

use intents_builder::refusal::common::{self, Common};
use intents_builder::refusal::{refused, RefusalText};

/// Why a build stops before it returns instructions.
pub type Stop = intents_builder::refusal::Stop<Refusal>;

/// A precondition that does not hold, as the builder returns it in `Refused`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    ZeroAmount,
    ZeroShares,
    VaultAssetMismatch,
    VaultAccountsMismatch,
    ProtocolLocked,
    VaultPaused,
    InsufficientBalance,
    MinSharesNotMet,
    InsufficientShares,
    InsufficientLiquidity,
}

impl intents_builder::refusal::Refusal for Refusal {
    fn text(self) -> RefusalText {
        match self {
            Self::ZeroAmount => Common::ZeroAmount.text(),
            Self::ZeroShares => Common::ZeroShares.text(),
            Self::VaultAssetMismatch => refused("vaultAssetMismatch", "the vault lends another asset"),
            Self::VaultAccountsMismatch => refused(
                "vaultAccountsMismatch",
                "the vault names other market accounts than the implementation derives",
            ),
            Self::ProtocolLocked => refused("protocolLocked", "the Jupiter Lend liquidity protocol is locked"),
            Self::VaultPaused => refused("vaultPaused", "the liquidity protocol paused the vault"),
            Self::InsufficientBalance => {
                refused(common::INSUFFICIENT_BALANCE, "the owner holds less of the asset than the amount")
            }
            Self::MinSharesNotMet => {
                refused("minSharesNotMet", "the amount buys fewer shares than minShares at the vault price")
            }
            Self::InsufficientShares => Common::InsufficientShares.text(),
            Self::InsufficientLiquidity => {
                refused(common::INSUFFICIENT_LIQUIDITY, "the vault holds less of the asset than minAmount")
            }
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
            (Refusal::ZeroShares, "zeroShares"),
            (Refusal::VaultAssetMismatch, "vaultAssetMismatch"),
            (Refusal::VaultAccountsMismatch, "vaultAccountsMismatch"),
            (Refusal::ProtocolLocked, "protocolLocked"),
            (Refusal::VaultPaused, "vaultPaused"),
            (Refusal::InsufficientBalance, "insufficientBalance"),
            (Refusal::MinSharesNotMet, "minSharesNotMet"),
            (Refusal::InsufficientShares, "insufficientShares"),
            (Refusal::InsufficientLiquidity, "insufficientLiquidity"),
        ];

        for (refusal, code) in pinned {
            assert_eq!(refusal.text().code, code);
        }
    }
}
