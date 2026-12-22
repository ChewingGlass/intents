pub use intents_builder::refusal::finish;
use intents_builder::refusal::{refused, RefusalText};

/// A precondition of the vote that does not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotSquads,
    BadAccount,
    WrongTransaction,
    NotAVoter,
    NotActive,
    Stale,
    NotAnExecutor,
    NotApproved,
    TimeLocked,
    NotAnInitiator,
    NotNextIndex,
    TooLarge,
    NotVaultSigner,
    UnsupportedAction,
    NotTheVault,
    Expired,
    UnusedTable,
    BadTable,
    NotEphemeralSigner,
    OtherExecute,
    BadMembers,
    CreationFee,
    Unchecked,
    AlreadyVoted,
    NoRoom,
    NothingLeft,
    NotNextNumber,
    NotTheCreator,
    NotADraft,
    SecondNewAccounts,
    ForeignSigner,
}

impl intents_builder::refusal::Refusal for Refusal {
    fn text(self) -> RefusalText {
        match self {
            Self::NotSquads => refused("notSquads", "an account is not the Squads v4 account that the vote needs"),
            Self::BadAccount => refused("badAccount", "a Squads account has data that the builder cannot read"),
            Self::WrongTransaction => refused("wrongTransaction", "the proposal or the transaction belongs to another multisig or index"),
            Self::NotAVoter => refused("notAVoter", "the member cannot vote on the multisig"),
            Self::NotActive => refused("notActive", "the proposal does not take votes"),
            Self::Stale => refused("stale", "a later change of the multisig made the proposal stale"),
            Self::NotAnExecutor => refused("notAnExecutor", "the member cannot execute transactions of the multisig"),
            Self::NotApproved => refused("notApproved", "the proposal is not approved"),
            Self::TimeLocked => refused("timeLocked", "the multisig's time lock has not passed since the approval"),
            Self::NotAnInitiator => refused("notAnInitiator", "the member cannot propose transactions of the multisig"),
            Self::NotNextIndex => refused("notNextIndex", "the index is not the multisig's next transaction index"),
            Self::TooLarge => refused("tooLarge", "the stated intent's instructions do not fit one Squads message"),
            Self::NotVaultSigner => refused("notVaultSigner", "a proposed instruction needs a signer other than the multisig's first vault"),
            Self::UnsupportedAction => refused("unsupportedAction", "the config transaction changes a spending limit, which the builder does not support"),
            Self::NotTheVault => refused("notTheVault", "the stated payer is not the multisig's first vault"),
            Self::Expired => refused("expired", "the expiry of the proposal has passed"),
            Self::UnusedTable => refused("unusedTable", "a lookup table loads no key of the stored transaction"),
            Self::BadTable => refused("badTable", "an account is not an active address lookup table"),
            Self::NotEphemeralSigner => refused("notEphemeralSigner", "a new account of the stated intent is not one of the transaction's first ephemeral signers"),
            Self::OtherExecute => refused("otherExecute", "the nested call is not one registry execute with the vault, the expiry and the rent cap of the inputs"),
            Self::BadMembers => refused("badMembers", "the members are empty or repeat, or the threshold is outside 1 to the member count"),
            Self::CreationFee => refused("creationFee", "the Squads program config charges a fee to create a multisig"),
            Self::Unchecked => refused("unchecked", "the transaction does not store one registry execute, so it was proposed outside the registry"),
            Self::AlreadyVoted => refused("alreadyVoted", "the member already cast this vote on the proposal"),
            Self::NoRoom => refused("noRoom", "the proposal account has no room for another cancellation"),
            Self::NothingLeft => refused("nothingLeft", "the batch holds no transaction that is left to execute"),
            Self::NotNextNumber => refused("notNextNumber", "the number is not the batch's next transaction number"),
            Self::NotTheCreator => refused("notTheCreator", "the member did not create the batch, and Squads lets only its creator add to it"),
            Self::NotADraft => refused("notADraft", "the batch is open for votes or closed, so it takes no more transactions"),
            Self::SecondNewAccounts => refused("secondNewAccounts", "another transaction of the batch makes new accounts, and a batch can hold only one that does"),
            Self::ForeignSigner => refused("foreignSigner", "the stored transaction takes the signature of an account that is not the multisig's vault or one of its new accounts"),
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
            (Refusal::NotSquads, "notSquads"),
            (Refusal::BadAccount, "badAccount"),
            (Refusal::WrongTransaction, "wrongTransaction"),
            (Refusal::NotAVoter, "notAVoter"),
            (Refusal::NotActive, "notActive"),
            (Refusal::Stale, "stale"),
            (Refusal::NotAnExecutor, "notAnExecutor"),
            (Refusal::NotApproved, "notApproved"),
            (Refusal::TimeLocked, "timeLocked"),
            (Refusal::NotAnInitiator, "notAnInitiator"),
            (Refusal::NotNextIndex, "notNextIndex"),
            (Refusal::TooLarge, "tooLarge"),
            (Refusal::NotVaultSigner, "notVaultSigner"),
            (Refusal::UnsupportedAction, "unsupportedAction"),
            (Refusal::NotTheVault, "notTheVault"),
            (Refusal::Expired, "expired"),
            (Refusal::UnusedTable, "unusedTable"),
            (Refusal::BadTable, "badTable"),
            (Refusal::NotEphemeralSigner, "notEphemeralSigner"),
            (Refusal::OtherExecute, "otherExecute"),
            (Refusal::BadMembers, "badMembers"),
            (Refusal::CreationFee, "creationFee"),
            (Refusal::Unchecked, "unchecked"),
            (Refusal::AlreadyVoted, "alreadyVoted"),
            (Refusal::NoRoom, "noRoom"),
            (Refusal::NothingLeft, "nothingLeft"),
            (Refusal::NotNextNumber, "notNextNumber"),
            (Refusal::NotTheCreator, "notTheCreator"),
            (Refusal::NotADraft, "notADraft"),
            (Refusal::SecondNewAccounts, "secondNewAccounts"),
            (Refusal::ForeignSigner, "foreignSigner"),
        ];

        for (refusal, code) in pinned {
            assert_eq!(refusal.text().code, code);
        }
    }
}
