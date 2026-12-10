//! The refusals of the builder: the preconditions that it reads before it builds.

use sdp_intents_builder::refusal::common::{self, Common};

/// A precondition that does not hold, as the builder returns it in `Refused`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    ZeroAmount,
    ZeroShares,
    NotAVault,
    VaultAssetMismatch,
    UnsupportedTokenProgram,
    VaultAccountsMismatch,
    LiquidityUnreadable,
    ProtocolLocked,
    VaultPaused,
    InsufficientBalance,
    MinSharesNotMet,
    InsufficientShares,
    InsufficientLiquidity,
}

impl sdp_intents_builder::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::ZeroAmount => Common::ZeroAmount.code(),
            Self::ZeroShares => Common::ZeroShares.code(),
            Self::NotAVault => "notAVault",
            Self::VaultAssetMismatch => "vaultAssetMismatch",
            Self::UnsupportedTokenProgram => common::UNSUPPORTED_TOKEN_PROGRAM,
            Self::VaultAccountsMismatch => "vaultAccountsMismatch",
            Self::LiquidityUnreadable => "liquidityUnreadable",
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
            Self::NotAVault => "the vault is not a Jupiter Lend earn market of the main market",
            Self::VaultAssetMismatch => "the vault lends another asset",
            Self::UnsupportedTokenProgram => "the asset is not an SPL Token mint",
            Self::VaultAccountsMismatch => "the vault names other market accounts than the implementation derives",
            Self::LiquidityUnreadable => "the liquidity account or the supply position of the vault is not readable",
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
    use sdp_intents_builder::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_and_messages_are_pinned() {
        let pinned = [
            (Refusal::ZeroAmount, "zeroAmount", "the amount is zero"),
            (Refusal::ZeroShares, "zeroShares", "the share amount is zero"),
            (Refusal::NotAVault, "notAVault", "the vault is not a Jupiter Lend earn market of the main market"),
            (Refusal::VaultAssetMismatch, "vaultAssetMismatch", "the vault lends another asset"),
            (Refusal::UnsupportedTokenProgram, "unsupportedTokenProgram", "the asset is not an SPL Token mint"),
            (
                Refusal::VaultAccountsMismatch,
                "vaultAccountsMismatch",
                "the vault names other market accounts than the implementation derives",
            ),
            (
                Refusal::LiquidityUnreadable,
                "liquidityUnreadable",
                "the liquidity account or the supply position of the vault is not readable",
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
