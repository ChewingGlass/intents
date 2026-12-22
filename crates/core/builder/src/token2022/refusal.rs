use crate::refusal::{refused, RefusalText};

use super::token_data::InvalidTokenData;

/// A precondition of the transfer that does not hold. Each one is a transfer that Token-2022
/// refuses, or one that the builder does not support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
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
    fn text(self) -> RefusalText {
        match self {
            Self::InvalidTokenData => {
                refused("invalidTokenData", "a Token-2022 account has data that the builder cannot read")
            }
            Self::NonTransferable => refused("nonTransferable", "the mint is non-transferable"),
            Self::MintPaused => refused("mintPaused", "the mint is paused"),
            Self::InterestBearing => {
                refused("interestBearing", "the mint is interest-bearing, and the builder does not transfer it")
            }
            Self::ScaledUiAmount => {
                refused("scaledUiAmount", "the mint has a scaled UI amount, and the builder does not transfer it")
            }
            Self::UnsupportedExtension => {
                refused("unsupportedExtension", "the mint has an extension that the builder does not know")
            }
            Self::NoSourceAccount => refused("noSourceAccount", "the sender has no token account for the mint"),
            Self::SourceFrozen => refused("sourceFrozen", "the sender's token account is frozen"),
            Self::InsufficientFunds => refused("insufficientFunds", "the sender holds less than the amount"),
            Self::DestinationFrozen => refused(
                "destinationFrozen",
                "the recipient's token account is frozen, or the mint freezes new accounts",
            ),
            Self::MemoRequired => refused("memoRequired", "the recipient's token account requires a memo"),
            Self::ConfidentialOnly => {
                refused("confidentialOnly", "the recipient's token account accepts only confidential transfers")
            }
            Self::HookUnresolvable => {
                refused("hookUnresolvable", "the builder cannot resolve the accounts of the mint's transfer hook")
            }
            Self::HookNeedsSigner => {
                refused("hookNeedsSigner", "the mint's transfer hook asks for a signer, and Token-2022 passes it none")
            }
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
    fn the_codes_are_pinned() {
        let pinned = [
            (Refusal::InvalidTokenData, "invalidTokenData"),
            (Refusal::NonTransferable, "nonTransferable"),
            (Refusal::MintPaused, "mintPaused"),
            (Refusal::InterestBearing, "interestBearing"),
            (Refusal::ScaledUiAmount, "scaledUiAmount"),
            (Refusal::UnsupportedExtension, "unsupportedExtension"),
            (Refusal::NoSourceAccount, "noSourceAccount"),
            (Refusal::SourceFrozen, "sourceFrozen"),
            (Refusal::InsufficientFunds, "insufficientFunds"),
            (Refusal::DestinationFrozen, "destinationFrozen"),
            (Refusal::MemoRequired, "memoRequired"),
            (Refusal::ConfidentialOnly, "confidentialOnly"),
            (Refusal::HookUnresolvable, "hookUnresolvable"),
            (Refusal::HookNeedsSigner, "hookNeedsSigner"),
        ];

        for (refusal, code) in pinned {
            assert_eq!(refusal.text().code, code);
        }
    }
}
