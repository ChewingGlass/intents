use intents_spec::chain::token::InvalidTokenData;

crate::refusals! {
    /// A precondition of the transfer that does not hold. Each one is a transfer that Token-2022
    /// refuses, or one that the builder does not support.
    pub enum Refusal {
        InvalidTokenData => ("invalidTokenData", "a Token-2022 account has data that the builder cannot read"),
        NonTransferable => ("nonTransferable", "the mint is non-transferable"),
        MintPaused => ("mintPaused", "the mint is paused"),
        InterestBearing => ("interestBearing", "the mint is interest-bearing, and the builder does not transfer it"),
        ScaledUiAmount => ("scaledUiAmount", "the mint has a scaled UI amount, and the builder does not transfer it"),
        UnsupportedExtension => ("unsupportedExtension", "the mint has an extension that the builder does not know"),
        NoSourceAccount => ("noSourceAccount", "the sender has no token account for the mint"),
        SourceFrozen => ("sourceFrozen", "the sender's token account is frozen"),
        InsufficientFunds => ("insufficientFunds", "the sender holds less than the amount"),
        DestinationFrozen => (
            "destinationFrozen",
            "the recipient's token account is frozen, or the mint freezes new accounts",
        ),
        MemoRequired => ("memoRequired", "the recipient's token account requires a memo"),
        ConfidentialOnly => ("confidentialOnly", "the recipient's token account accepts only confidential transfers"),
        HookUnresolvable => ("hookUnresolvable", "the builder cannot resolve the accounts of the mint's transfer hook"),
        HookNeedsSigner => (
            "hookNeedsSigner",
            "the mint's transfer hook asks for a signer, and Token-2022 passes it none",
        ),
    }
}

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
