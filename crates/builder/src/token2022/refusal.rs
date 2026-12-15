use super::token_data::InvalidTokenData;

/// A precondition of the transfer that does not hold. Each one is a transfer that Token-2022
/// refuses, or one that the builder does not support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotToken2022Mint,
    InvalidTokenData,
    NonTransferable,
    MintPaused,
    InterestBearing,
    ScaledUiAmount,
    UnsupportedExtension,
    NoSourceAccount,
    SourceFrozen,
    InsufficientFunds,
    DestinationFrozen,
    MemoRequired,
    ConfidentialOnly,
    HookUnresolvable,
    HookNeedsSigner,
}

impl crate::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::NotToken2022Mint => "notToken2022Mint",
            Self::InvalidTokenData => "invalidTokenData",
            Self::NonTransferable => "nonTransferable",
            Self::MintPaused => "mintPaused",
            Self::InterestBearing => "interestBearing",
            Self::ScaledUiAmount => "scaledUiAmount",
            Self::UnsupportedExtension => "unsupportedExtension",
            Self::NoSourceAccount => "noSourceAccount",
            Self::SourceFrozen => "sourceFrozen",
            Self::InsufficientFunds => "insufficientFunds",
            Self::DestinationFrozen => "destinationFrozen",
            Self::MemoRequired => "memoRequired",
            Self::ConfidentialOnly => "confidentialOnly",
            Self::HookUnresolvable => "hookUnresolvable",
            Self::HookNeedsSigner => "hookNeedsSigner",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::NotToken2022Mint => "the mint is not a Token-2022 mint",
            Self::InvalidTokenData => "a Token-2022 account has data that the builder cannot read",
            Self::NonTransferable => "the mint is non-transferable",
            Self::MintPaused => "the mint is paused",
            Self::InterestBearing => "the mint is interest-bearing, and the builder does not transfer it",
            Self::ScaledUiAmount => "the mint has a scaled UI amount, and the builder does not transfer it",
            Self::UnsupportedExtension => "the mint has an extension that the builder does not know",
            Self::NoSourceAccount => "the sender has no token account for the mint",
            Self::SourceFrozen => "the sender's token account is frozen",
            Self::InsufficientFunds => "the sender holds less than the amount",
            Self::DestinationFrozen => "the recipient's token account is frozen, or the mint freezes new accounts",
            Self::MemoRequired => "the recipient's token account requires a memo",
            Self::ConfidentialOnly => "the recipient's token account accepts only confidential transfers",
            Self::HookUnresolvable => "the builder cannot resolve the accounts of the mint's transfer hook",
            Self::HookNeedsSigner => "the mint's transfer hook asks for a signer, and Token-2022 passes it none",
        }
    }
}

pub type Stop = crate::refusal::Stop<Refusal>;

impl From<InvalidTokenData> for Refusal {
    fn from(_: InvalidTokenData) -> Self {
        Self::InvalidTokenData
    }
}

impl From<InvalidTokenData> for Stop {
    fn from(_: InvalidTokenData) -> Self {
        Self::Refused(Refusal::InvalidTokenData)
    }
}

#[cfg(test)]
mod tests {
    use crate::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_and_messages_are_pinned() {
        let pinned = [
            (Refusal::NotToken2022Mint, "notToken2022Mint", "the mint is not a Token-2022 mint"),
            (
                Refusal::InvalidTokenData,
                "invalidTokenData",
                "a Token-2022 account has data that the builder cannot read",
            ),
            (Refusal::NonTransferable, "nonTransferable", "the mint is non-transferable"),
            (Refusal::MintPaused, "mintPaused", "the mint is paused"),
            (
                Refusal::InterestBearing,
                "interestBearing",
                "the mint is interest-bearing, and the builder does not transfer it",
            ),
            (
                Refusal::ScaledUiAmount,
                "scaledUiAmount",
                "the mint has a scaled UI amount, and the builder does not transfer it",
            ),
            (
                Refusal::UnsupportedExtension,
                "unsupportedExtension",
                "the mint has an extension that the builder does not know",
            ),
            (Refusal::NoSourceAccount, "noSourceAccount", "the sender has no token account for the mint"),
            (Refusal::SourceFrozen, "sourceFrozen", "the sender's token account is frozen"),
            (Refusal::InsufficientFunds, "insufficientFunds", "the sender holds less than the amount"),
            (
                Refusal::DestinationFrozen,
                "destinationFrozen",
                "the recipient's token account is frozen, or the mint freezes new accounts",
            ),
            (Refusal::MemoRequired, "memoRequired", "the recipient's token account requires a memo"),
            (
                Refusal::ConfidentialOnly,
                "confidentialOnly",
                "the recipient's token account accepts only confidential transfers",
            ),
            (
                Refusal::HookUnresolvable,
                "hookUnresolvable",
                "the builder cannot resolve the accounts of the mint's transfer hook",
            ),
            (
                Refusal::HookNeedsSigner,
                "hookNeedsSigner",
                "the mint's transfer hook asks for a signer, and Token-2022 passes it none",
            ),
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }
    }
}
