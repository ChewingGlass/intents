pub use intents_builder::refusal::finish;

intents_builder::refusals! {
    /// A precondition of the vote that does not hold.
    pub enum Refusal {
        NotSquads => ("notSquads", "an account is not the Squads v4 account that the vote needs"),
        BadAccount => ("badAccount", "a Squads account has data that the builder cannot read"),
        WrongTransaction => (
            "wrongTransaction",
            "the proposal or the transaction belongs to another multisig or index",
        ),
        NotAVoter => ("notAVoter", "the member cannot vote on the multisig"),
        NotActive => ("notActive", "the proposal does not take votes"),
        Stale => ("stale", "a later change of the multisig made the proposal stale"),
        NotAnExecutor => ("notAnExecutor", "the member cannot execute transactions of the multisig"),
        NotApproved => ("notApproved", "the proposal is not approved"),
        TimeLocked => ("timeLocked", "the multisig's time lock has not passed since the approval"),
        NotAnInitiator => ("notAnInitiator", "the member cannot propose transactions of the multisig"),
        NotNextIndex => ("notNextIndex", "the index is not the multisig's next transaction index"),
        TooLarge => ("tooLarge", "the stated intent's instructions do not fit one Squads message"),
        NotVaultSigner => (
            "notVaultSigner",
            "a proposed instruction needs a signer other than the multisig's first vault",
        ),
        UnsupportedAction => (
            "unsupportedAction",
            "the config transaction changes a spending limit, which the builder does not support",
        ),
        NotTheVault => ("notTheVault", "the stated payer is not the multisig's first vault"),
        Expired => ("expired", "the expiry of the proposal has passed"),
        UnusedTable => ("unusedTable", "a lookup table loads no key of the stored transaction"),
        BadTable => ("badTable", "an account is not an active address lookup table"),
        NotEphemeralSigner => (
            "notEphemeralSigner",
            "a new account of the stated intent is not one of the transaction's first ephemeral signers",
        ),
        OtherExecute => (
            "otherExecute",
            "the nested call is not one registry execute with the vault, the expiry and the rent cap of the inputs",
        ),
        BadMembers => (
            "badMembers",
            "the members are empty or repeat, or the threshold is outside 1 to the member count",
        ),
        CreationFee => ("creationFee", "the Squads program config charges a fee to create a multisig"),
        Unchecked => (
            "unchecked",
            "the transaction does not store one registry execute, so it was proposed outside the registry",
        ),
        AlreadyVoted => ("alreadyVoted", "the member already cast this vote on the proposal"),
        NothingLeft => ("nothingLeft", "the batch holds no transaction that is left to execute"),
        NotNextNumber => ("notNextNumber", "the number is not the batch's next transaction number"),
        NotTheCreator => (
            "notTheCreator",
            "the member did not create the batch, and Squads lets only its creator add to it",
        ),
        NotADraft => ("notADraft", "the batch is open for votes or closed, so it takes no more transactions"),
        SecondNewAccounts => (
            "secondNewAccounts",
            "another transaction of the batch makes new accounts, and a batch can hold only one that does",
        ),
        ForeignSigner => (
            "foreignSigner",
            "the stored transaction takes the signature of an account that is not the multisig's vault or one of its new accounts",
        ),
    }
}

impl From<crate::squads::Malformed> for Refusal {
    fn from(_: crate::squads::Malformed) -> Self {
        Self::BadAccount
    }
}
