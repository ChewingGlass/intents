pub use sdp_intents_builder::refusal::finish;
use sdp_intents_builder::stated::Refusal as StatedRefusal;

/// A precondition of the vote that does not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotSquads,
    Stated(StatedRefusal),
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
    NotBindable,
    Uncovered,
    Expired,
    BadCheck,
    UnusedTable,
    BadTable,
    NotEphemeralSigner,
    BadMembers,
    CreationFee,
    Unchecked,
    AssertionsRequired,
    AlreadyVoted,
    NoRoom,
}

impl sdp_intents_builder::refusal::Refusal for Refusal {
    fn code(self) -> &'static str {
        match self {
            Self::NotSquads => "notSquads",
            Self::Stated(stated) => stated.code(),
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
            Self::NotBindable => "notBindable",
            Self::Uncovered => "uncovered",
            Self::Expired => "expired",
            Self::BadCheck => "badCheck",
            Self::UnusedTable => "unusedTable",
            Self::BadTable => "badTable",
            Self::NotEphemeralSigner => "notEphemeralSigner",
            Self::BadMembers => "badMembers",
            Self::CreationFee => "creationFee",
            Self::Unchecked => "unchecked",
            Self::AssertionsRequired => "assertionsRequired",
            Self::AlreadyVoted => "alreadyVoted",
            Self::NoRoom => "noRoom",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Self::NotSquads => "an account is not the Squads v4 account that the vote needs",
            Self::Stated(StatedRefusal::ReentersBuilder) => {
                "the stated intent's builder is the Squads builder, which its check cannot call"
            }
            Self::Stated(stated) => stated.message(),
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
            Self::NotBindable => "the stored transaction has no ephemeral signer to bind its checks to",
            Self::Uncovered => "an instruction of the stored transaction is outside every checked segment",
            Self::Expired => "the expiry of the proposal or of its stored checks has passed",
            Self::BadCheck => "a stored check of the transaction does not parse",
            Self::UnusedTable => "a lookup table loads no key of the stored transaction",
            Self::BadTable => "an account is not an active address lookup table",
            Self::NotEphemeralSigner => {
                "a signer input of the stated intent is neither the vault nor the transaction's ephemeral signer at its position"
            }
            Self::BadMembers => "the members are empty or repeat, or the threshold is outside 1 to the member count",
            Self::CreationFee => "the Squads program config charges a fee to create a multisig",
            Self::AssertionsRequired => "each stored intent requires settlement assertions",
            Self::Unchecked => "no stored check holds the transaction's intent, so it was proposed outside the registry",
            Self::AlreadyVoted => "the member already cast this vote on the proposal",
            Self::NoRoom => "the proposal account has no room for another cancellation",
        }
    }
}

pub type Stop = sdp_intents_builder::refusal::Stop<Refusal>;

impl From<StatedRefusal> for Refusal {
    fn from(refusal: StatedRefusal) -> Self {
        Self::Stated(refusal)
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_builder::refusal::Refusal as _;

    use super::*;

    #[test]
    fn the_codes_and_messages_are_pinned() {
        let pinned = [
            (Refusal::NotSquads, "notSquads", "an account is not the Squads v4 account that the vote needs"),
            (Refusal::BadAccount, "badAccount", "a Squads account has data that the builder cannot read"),
            (Refusal::WrongTransaction, "wrongTransaction", "the proposal or the transaction belongs to another multisig or index"),
            (Refusal::NotAVoter, "notAVoter", "the member cannot vote on the multisig"),
            (Refusal::NotActive, "notActive", "the proposal does not take votes"),
            (Refusal::Stale, "stale", "a later change of the multisig made the proposal stale"),
            (Refusal::NotAnExecutor, "notAnExecutor", "the member cannot execute transactions of the multisig"),
            (Refusal::NotApproved, "notApproved", "the proposal is not approved"),
            (Refusal::TimeLocked, "timeLocked", "the multisig's time lock has not passed since the approval"),
            (Refusal::NotAnInitiator, "notAnInitiator", "the member cannot propose transactions of the multisig"),
            (Refusal::NotNextIndex, "notNextIndex", "the index is not the multisig's next transaction index"),
            (Refusal::Stated(StatedRefusal::NotAVersion), "notAVersion", "the interface or the implementation is not a version account of the registry"),
            (Refusal::Stated(StatedRefusal::BadIntent), "badIntent", "the stated intent does not bind to its documents, or does not build"),
            (Refusal::Stated(StatedRefusal::NotBuildable), "notBuildable", "the stated intent's recipe is not static or program, so the builder cannot build it"),
            (Refusal::Stated(StatedRefusal::BadBuild), "badBuild", "the planner's build of the stated intent does not parse"),
            (Refusal::TooLarge, "tooLarge", "the stated intent's instructions do not fit one Squads message"),
            (Refusal::NotVaultSigner, "notVaultSigner", "a proposed instruction needs a signer other than the multisig's first vault"),
            (Refusal::UnsupportedAction, "unsupportedAction", "the config transaction changes a spending limit, which the builder does not support"),
            (Refusal::NotTheVault, "notTheVault", "the stated payer is not the multisig's first vault"),
            (Refusal::NotBindable, "notBindable", "the stored transaction has no ephemeral signer to bind its checks to"),
            (Refusal::Uncovered, "uncovered", "an instruction of the stored transaction is outside every checked segment"),
            (Refusal::Stated(StatedRefusal::ReentersBuilder), "reentersBuilder", "the stated intent's builder is the Squads builder, which its check cannot call"),
            (Refusal::Expired, "expired", "the expiry of the proposal or of its stored checks has passed"),
            (Refusal::BadCheck, "badCheck", "a stored check of the transaction does not parse"),
            (Refusal::UnusedTable, "unusedTable", "a lookup table loads no key of the stored transaction"),
            (Refusal::BadTable, "badTable", "an account is not an active address lookup table"),
            (Refusal::NotEphemeralSigner, "notEphemeralSigner", "a signer input of the stated intent is neither the vault nor the transaction's ephemeral signer at its position"),
            (Refusal::BadMembers, "badMembers", "the members are empty or repeat, or the threshold is outside 1 to the member count"),
            (Refusal::CreationFee, "creationFee", "the Squads program config charges a fee to create a multisig"),
            (Refusal::AssertionsRequired, "assertionsRequired", "each stored intent requires settlement assertions"),
            (Refusal::Unchecked, "unchecked", "no stored check holds the transaction's intent, so it was proposed outside the registry"),
            (Refusal::AlreadyVoted, "alreadyVoted", "the member already cast this vote on the proposal"),
            (Refusal::NoRoom, "noRoom", "the proposal account has no room for another cancellation"),
        ];

        for (refusal, code, message) in pinned {
            assert_eq!((refusal.code(), refusal.message()), (code, message));
        }
    }
}
