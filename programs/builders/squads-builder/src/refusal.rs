pub use intents_builder::refusal::finish;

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
    fn code(self) -> &'static str {
        match self {
            Self::NotSquads => "notSquads",
            Self::BadAccount => "badAccount",
            Self::WrongTransaction => "wrongTransaction",
            Self::NotAVoter => "notAVoter",
            Self::NotActive => "notActive",
            Self::Stale => "stale",
            Self::NotAnExecutor => "notAnExecutor",
            Self::NotApproved => "notApproved",
            Self::TimeLocked => "timeLocked",
            Self::NotAnInitiator => "notAnInitiator",
            Self::NotNextIndex => "notNextIndex",
            Self::TooLarge => "tooLarge",
            Self::NotVaultSigner => "notVaultSigner",
            Self::UnsupportedAction => "unsupportedAction",
            Self::NotTheVault => "notTheVault",
            Self::Expired => "expired",
            Self::UnusedTable => "unusedTable",
            Self::BadTable => "badTable",
            Self::NotEphemeralSigner => "notEphemeralSigner",
            Self::OtherExecute => "otherExecute",
            Self::BadMembers => "badMembers",
            Self::CreationFee => "creationFee",
            Self::Unchecked => "unchecked",
            Self::AlreadyVoted => "alreadyVoted",
            Self::NoRoom => "noRoom",
            Self::NothingLeft => "nothingLeft",
            Self::NotNextNumber => "notNextNumber",
            Self::NotTheCreator => "notTheCreator",
            Self::NotADraft => "notADraft",
            Self::SecondNewAccounts => "secondNewAccounts",
            Self::ForeignSigner => "foreignSigner",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::NotSquads => "an account is not the Squads v4 account that the vote needs",
            Self::BadAccount => "a Squads account has data that the builder cannot read",
            Self::WrongTransaction => "the proposal or the transaction belongs to another multisig or index",
            Self::NotAVoter => "the member cannot vote on the multisig",
            Self::NotActive => "the proposal does not take votes",
            Self::Stale => "a later change of the multisig made the proposal stale",
            Self::NotAnExecutor => "the member cannot execute transactions of the multisig",
            Self::NotApproved => "the proposal is not approved",
            Self::TimeLocked => "the multisig's time lock has not passed since the approval",
            Self::NotAnInitiator => "the member cannot propose transactions of the multisig",
            Self::NotNextIndex => "the index is not the multisig's next transaction index",
            Self::TooLarge => "the stated intent's instructions do not fit one Squads message",
            Self::NotVaultSigner => "a proposed instruction needs a signer other than the multisig's first vault",
            Self::UnsupportedAction => {
                "the config transaction changes a spending limit, which the builder does not support"
            }
            Self::NotTheVault => "the stated payer is not the multisig's first vault",
            Self::Expired => "the expiry of the proposal has passed",
            Self::UnusedTable => "a lookup table loads no key of the stored transaction",
            Self::BadTable => "an account is not an active address lookup table",
            Self::NotEphemeralSigner => {
                "a new account of the stated intent is not one of the transaction's first ephemeral signers"
            }
            Self::OtherExecute => {
                "the nested call is not one registry execute with the vault, the expiry and the rent cap of the inputs"
            }
            Self::BadMembers => "the members are empty or repeat, or the threshold is outside 1 to the member count",
            Self::CreationFee => "the Squads program config charges a fee to create a multisig",
            Self::Unchecked => {
                "the transaction does not store one registry execute, so it was proposed outside the registry"
            }
            Self::AlreadyVoted => "the member already cast this vote on the proposal",
            Self::NoRoom => "the proposal account has no room for another cancellation",
            Self::NothingLeft => "the batch holds no transaction that is left to execute",
            Self::NotNextNumber => "the number is not the batch's next transaction number",
            Self::NotTheCreator => "the member did not create the batch, and Squads lets only its creator add to it",
            Self::NotADraft => "the batch is open for votes or closed, so it takes no more transactions",
            Self::SecondNewAccounts => {
                "another transaction of the batch makes new accounts, and a batch can hold only one that does"
            }
            Self::ForeignSigner => {
                "the stored transaction takes the signature of an account that is not the multisig's vault or one of its new accounts"
            }
        }
    }
}

pub type Stop = intents_builder::refusal::Stop<Refusal>;

#[cfg(test)]
mod tests {
    use intents_builder::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_and_messages_are_pinned() {
        let pinned = [
            (Refusal::NotSquads, "notSquads", "an account is not the Squads v4 account that the vote needs"),
            (Refusal::BadAccount, "badAccount", "a Squads account has data that the builder cannot read"),
            (
                Refusal::WrongTransaction,
                "wrongTransaction",
                "the proposal or the transaction belongs to another multisig or index",
            ),
            (Refusal::NotAVoter, "notAVoter", "the member cannot vote on the multisig"),
            (Refusal::NotActive, "notActive", "the proposal does not take votes"),
            (Refusal::Stale, "stale", "a later change of the multisig made the proposal stale"),
            (Refusal::NotAnExecutor, "notAnExecutor", "the member cannot execute transactions of the multisig"),
            (Refusal::NotApproved, "notApproved", "the proposal is not approved"),
            (Refusal::TimeLocked, "timeLocked", "the multisig's time lock has not passed since the approval"),
            (Refusal::NotAnInitiator, "notAnInitiator", "the member cannot propose transactions of the multisig"),
            (Refusal::NotNextIndex, "notNextIndex", "the index is not the multisig's next transaction index"),
            (Refusal::TooLarge, "tooLarge", "the stated intent's instructions do not fit one Squads message"),
            (
                Refusal::NotVaultSigner,
                "notVaultSigner",
                "a proposed instruction needs a signer other than the multisig's first vault",
            ),
            (
                Refusal::UnsupportedAction,
                "unsupportedAction",
                "the config transaction changes a spending limit, which the builder does not support",
            ),
            (Refusal::NotTheVault, "notTheVault", "the stated payer is not the multisig's first vault"),
            (Refusal::Expired, "expired", "the expiry of the proposal has passed"),
            (Refusal::UnusedTable, "unusedTable", "a lookup table loads no key of the stored transaction"),
            (Refusal::BadTable, "badTable", "an account is not an active address lookup table"),
            (
                Refusal::NotEphemeralSigner,
                "notEphemeralSigner",
                "a new account of the stated intent is not one of the transaction's first ephemeral signers",
            ),
            (
                Refusal::OtherExecute,
                "otherExecute",
                "the nested call is not one registry execute with the vault, the expiry and the rent cap of the inputs",
            ),
            (
                Refusal::BadMembers,
                "badMembers",
                "the members are empty or repeat, or the threshold is outside 1 to the member count",
            ),
            (Refusal::CreationFee, "creationFee", "the Squads program config charges a fee to create a multisig"),
            (
                Refusal::Unchecked,
                "unchecked",
                "the transaction does not store one registry execute, so it was proposed outside the registry",
            ),
            (Refusal::AlreadyVoted, "alreadyVoted", "the member already cast this vote on the proposal"),
            (Refusal::NoRoom, "noRoom", "the proposal account has no room for another cancellation"),
            (Refusal::NothingLeft, "nothingLeft", "the batch holds no transaction that is left to execute"),
            (Refusal::NotNextNumber, "notNextNumber", "the number is not the batch's next transaction number"),
            (
                Refusal::NotTheCreator,
                "notTheCreator",
                "the member did not create the batch, and Squads lets only its creator add to it",
            ),
            (
                Refusal::NotADraft,
                "notADraft",
                "the batch is open for votes or closed, so it takes no more transactions",
            ),
            (
                Refusal::SecondNewAccounts,
                "secondNewAccounts",
                "another transaction of the batch makes new accounts, and a batch can hold only one that does",
            ),
            (
                Refusal::ForeignSigner,
                "foreignSigner",
                "the stored transaction takes the signature of an account that is not the multisig's vault or one of its new accounts",
            ),
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }
    }
}
