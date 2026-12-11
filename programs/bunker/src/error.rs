use anchor_lang::prelude::*;

#[error_code]
pub enum BunkerError {
    #[msg("An account is not the one that the bunker expects")]
    WrongAccount,
    #[msg("The instruction data does not parse")]
    BadData,
    #[msg("The signature is not the owner's signature of the text")]
    WrongSignature,
    #[msg("The message is expired, starts in the future, or exceeds the wallet's maximum message lifetime")]
    InvalidWindow,
    #[msg("The text names a nonce that its lane or the bunker's epoch has moved past")]
    StaleNonce,
    #[msg("A bunker has lanes 0 to 7")]
    BadLane,
    #[msg("The bunker is not a version that this instruction reads")]
    WrongVersion,
    #[msg("The intent runs an implementation that no entry of the vault's scope permits")]
    OutOfScope,
    #[msg("A widening names a mode that runs fewer intents, or a narrowing one that runs more")]
    WrongScopeDirection,
    #[msg("A scope name is not a canonical org:, interface: or impl: rule")]
    BadScopeName,
    #[msg("A scope name is longer than the 94 bytes that an entry holds")]
    ScopeNameTooLong,
    #[msg("The change adds an entry that the scope holds, removes one that it does not hold, or names one twice")]
    ScopeEntryConflict,
    #[msg("The scope change adds or removes no entry and keeps the mode")]
    NoScopeChange,
    #[msg("The off-chain message header is not one that the spec defines, does not name the owner, or does not fit the text")]
    BadEnvelope,
    #[msg("The signature names another owner kind than the bunker records")]
    WrongOwnerKind,
    #[msg("The owner's key account is missing, not complete, or not the key of the owner's kind")]
    WrongKeyAccount,
    #[msg("The instruction does not take this owner kind")]
    UnknownOwnerKind,
    #[msg("The signature buffer is missing, is not the writer's buffer for this bunker, or is named beside a signature in the args")]
    WrongSignatureBuffer,
    #[msg("The new owner is the bunker's owner")]
    NoOwnerChange,
    #[msg("The new maximum message lifetime is the bunker's maximum")]
    NoSettingsChange,
    #[msg("The vault's wallet lookup exists")]
    VaultExists,
    #[msg("The signer is not the bunker's config authority, or the bunker has none and the signer is not its vault")]
    WrongAuthority,
    #[msg("The bunker program is paused, so no intent runs")]
    Paused,
    #[msg("The signer is not the pause authority")]
    NotPauseAuthority,
    #[msg("The signer is not the bunker program's upgrade authority")]
    NotUpgradeAuthority,
    #[msg(
        "An Ed25519 new owner does not sign the transaction, or an ML-DSA-44 new owner does not sign the accept text"
    )]
    NewOwnerUnproven,
    #[msg("The bunker holds no proposal of this owner, kind and expiry, or a later admin call cancelled it")]
    NoOwnerProposal,
    #[msg("The owner proposal has expired, or its expiry is not in the next seven days")]
    ProposalExpiry,
}
