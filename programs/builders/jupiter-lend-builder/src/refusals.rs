//! The refusals of the builder: the preconditions that it reads before it builds.

use intents_builder::refusal::common::{self, Common};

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
    fn code(self) -> &'static str {
        match self {
            Self::ZeroAmount => Common::ZeroAmount.code(),
            Self::ZeroShares => Common::ZeroShares.code(),
            Self::VaultAssetMismatch => "vaultAssetMismatch",
            Self::VaultAccountsMismatch => "vaultAccountsMismatch",
            Self::ProtocolLocked => "protocolLocked",
            Self::VaultPaused => "vaultPaused",
            Self::InsufficientBalance => common::INSUFFICIENT_BALANCE,
            Self::MinSharesNotMet => "minSharesNotMet",
            Self::InsufficientShares => Common::InsufficientShares.code(),
            Self::InsufficientLiquidity => common::INSUFFICIENT_LIQUIDITY,
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::ZeroAmount => Common::ZeroAmount.message(),
            Self::ZeroShares => Common::ZeroShares.message(),
            Self::VaultAssetMismatch => "the vault lends another asset",
            Self::VaultAccountsMismatch => "the vault names other market accounts than the implementation derives",
            Self::ProtocolLocked => "the Jupiter Lend liquidity protocol is locked",
            Self::VaultPaused => "the liquidity protocol paused the vault",
            Self::InsufficientBalance => "the owner holds less of the asset than the amount",
            Self::MinSharesNotMet => "the amount buys fewer shares than minShares at the vault price",
            Self::InsufficientShares => Common::InsufficientShares.message(),
            Self::InsufficientLiquidity => "the vault holds less of the asset than minAmount",
        }
    }
}

#[cfg(test)]
mod tests {
    use intents_builder::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_and_messages_are_pinned() {
        let pinned = [
            (Refusal::ZeroAmount, "zeroAmount", "the amount is zero"),
            (Refusal::ZeroShares, "zeroShares", "the share amount is zero"),
            (Refusal::VaultAssetMismatch, "vaultAssetMismatch", "the vault lends another asset"),
            (
                Refusal::VaultAccountsMismatch,
                "vaultAccountsMismatch",
                "the vault names other market accounts than the implementation derives",
            ),
            (Refusal::ProtocolLocked, "protocolLocked", "the Jupiter Lend liquidity protocol is locked"),
            (Refusal::VaultPaused, "vaultPaused", "the liquidity protocol paused the vault"),
            (Refusal::InsufficientBalance, "insufficientBalance", "the owner holds less of the asset than the amount"),
            (
                Refusal::MinSharesNotMet,
                "minSharesNotMet",
                "the amount buys fewer shares than minShares at the vault price",
            ),
            (Refusal::InsufficientShares, "insufficientShares", "the owner holds fewer shares than the share amount"),
            (
                Refusal::InsufficientLiquidity,
                "insufficientLiquidity",
                "the vault holds less of the asset than minAmount",
            ),
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }
    }
}
