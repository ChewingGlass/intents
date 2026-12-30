use anchor_lang::prelude::*;

#[error_code]
pub enum RegistryError {
    #[msg("A name holds 1 to 64 letters, digits, '.', '-', and '_'")]
    BadName,
    #[msg("The name hash is not the SHA-256 of the name")]
    WrongNameHash,
    #[msg("The signer is not the authority that the instruction needs")]
    WrongAuthority,
    #[msg("An account is not the registry account that the instruction needs")]
    WrongAccount,
    #[msg("The index is of another kind")]
    WrongIndexKind,
    #[msg("The buffer is written by another key, or its length differs")]
    WrongBuffer,
    #[msg("The bytes reach past the end of the buffer")]
    OutOfBuffer,
    #[msg("The document is larger than 10,000 bytes")]
    DocumentTooLarge,
    #[msg("The buffer does not hash to the hash in the instruction")]
    WrongDocumentHash,
    #[msg("The document does not parse, or breaks a limit")]
    BadDocument,
    #[msg("The document's id does not match the index")]
    WrongDocumentId,
    #[msg("The interface index does not list the interface version that the implementation names")]
    InterfaceVersionNotPublished,
    #[msg("The version is published already")]
    AlreadyPublished,
    #[msg("The index does not list the version")]
    VersionNotPublished,
    #[msg("The head version cannot be removed. Move the head first.")]
    RemovesHead,
    #[msg("The interface approves the implementation already")]
    AlreadyApproved,
    #[msg("The implementation or the version is not approved")]
    NotApproved,
    #[msg("The implementation refuses the intent")]
    RecipeRefused,
    #[msg("An account differs from the one that the implementation derives at its place")]
    WrongRecipeAccount,
    #[msg("A registry instruction that checks intents is in the built instructions")]
    RegistryInstructionInSpan,
    #[msg("An instruction differs from what the implementation builds")]
    WrongInstruction,
    #[msg("The builder returned no BuiltV1")]
    BadBuilderResult,
    #[msg("The version was removed, so it cannot be published, approved, or made the head again. No interface version can be published beside a removed one of its major.")]
    VersionRemoved,
    #[msg("The guarded accounts are not the accounts that the span can change")]
    WrongGuardedAccounts,
    #[msg("The registry cannot guard the postconditions of the intent")]
    AssertionsRefused,
    #[msg("The outputs differ from the implementation's or the builder's")]
    WrongOutputs,
    #[msg("A built instruction calls a program that the implementation's invokesOnly does not list")]
    ProgramNotListed,
    #[msg("The instruction does not take a recipe of this kind")]
    WrongRecipeKind,
    #[msg("The implementation is for another cluster than the registry serves")]
    WrongCluster,
    #[msg("Only the registry admin creates organizations while the registry gates them")]
    OrganizationsGated,
    #[msg("The signer is not the upgrade authority of the registry program")]
    NotUpgradeAuthority,
    #[msg("The intent expired: the cluster's clock is past the layout's expiry")]
    IntentExpired,
    #[msg("The replacement is not another index of the same kind and interface")]
    WrongReplacement,
    #[msg("A postcondition of the intent does not hold after its instructions")]
    PostconditionFailed,
    #[msg("A built instruction names a signer that is no payer and no signer input")]
    UnexpectedSigner,
    #[msg("The intent's message does not render: an account is missing, or the text is not printable")]
    BadMessage,
    #[msg("The nested call does not parse, its accounts are wrong, or the step names no nested call")]
    WrongNestedIntent,
    #[msg("The nested call is not the one that the stated intent or the intent output names")]
    NestedCallDiffers,
    #[msg("A nested intent holds an intent of its own, or the check admits none")]
    NestedIntent,
    #[msg(
        "A label is 1 to 30 printable characters without '|', '{', or '}', and a kind is 1 to 31 of a-z, 0-9, and '.'"
    )]
    BadLabel,
    #[msg("The list holds this label for another address")]
    LabelTaken,
    #[msg("A list holds at most 255 kinds")]
    TooManyKinds,
    #[msg("The list does not hold this address")]
    UnknownLabel,
    #[msg("The label book is not the own book of the step's principal")]
    WrongLabelBook,
    #[msg("The lists of addresses, labels, and kinds differ in length")]
    UnevenLabels,
    #[msg("A minor version of an interface moves or changes an input, an output, or a postcondition of another")]
    IncompatibleVersion,
    #[msg("A built instruction names the fee payer, which pays no rent and is no signer input")]
    FeePayerNamed,
    #[msg("Nothing checks the stored message that the intent output names when it runs")]
    UncheckedOutput,
    #[msg("The intent names an interface version other than the one that the implementation's range resolves to under the head")]
    InterfaceNotResolved,
    #[msg("The definition pause authority paused an interface or an implementation that the intent uses")]
    DefinitionPaused,
    #[msg("The signer is not the definition pause authority")]
    NotPauseAuthority,
    #[msg("The message can print the same text for two intents, because a value can run into the text after it")]
    AmbiguousMessage,
    #[msg("The message does not print an interface input that can change what the transaction does")]
    UnprintedInput,
    #[msg("The builder does not match the approved deployment")]
    BuilderDeployment,
    #[msg("This implementation version already has an immutable builder pin")]
    BuilderPinExists,
    #[msg("The signer is not the definition pause admin")]
    NotPauseAdmin,
    #[msg("This intent is outside the scope")]
    OutOfScope,
    #[msg("A scope account or rule is invalid")]
    InvalidScope,
    #[msg("The scope lock refuses this change")]
    ScopeLocked,
    #[msg("The scope limit is invalid for this interface")]
    InvalidScopeLimit,
    #[msg("The scope guard is unavailable")]
    ScopeGuardUnavailable,
    #[msg("The scope's loosening delay has not passed")]
    ScopeChangeNotReady,
    #[msg("execute holds no step")]
    NoSteps,
    #[msg("A step names an account position past the remaining accounts, or fewer than its four documents")]
    WrongStepAccounts,
    #[msg("A principal's own scope account is not among the accounts")]
    ScopeMissing,
    #[msg("The builder did not write its result into the result account that it owns")]
    WrongResultAccount,
    #[msg("The top-up of the result account is more than the step's rent cap")]
    RentCapExceeded,
    #[msg("The principal does not sign the call")]
    PrincipalNotSigner,
    #[msg("The relay fee is zero, has no principal to pay it, or the principal is the fee payer")]
    RelayFeeInvalid,
    #[msg("The guard entries are not the guards of the principal's scope, or a guard account is wrong or missing")]
    WrongGuardAccounts,
    #[msg("The implementation runs as a direct op, which execute refuses")]
    RunsDirect,
    #[msg("check_direct accepts only an implementation that runs as a direct op")]
    NotDirect,
    #[msg("The calls differ from what the implementation builds for the direct op")]
    DirectDiffers,
    #[msg("A guarded scope refuses a direct op that writes an account of the principal")]
    GuardedDirect,
    #[msg("The bundle form does not match the steps of execute")]
    WrongBundleForm,
    #[msg("The rendered text is longer than return data holds")]
    TextTooLong,
    #[msg("A built instruction names an executor PDA of the bundle or the step's result account")]
    ReservedAccountInSpan,
    #[msg("A direct op that a builder builds needs a builder pin on its implementation version")]
    UnpinnedDirectBuilder,
    #[msg("This step cannot read the output of an earlier step")]
    ChainNotAllowed,
    #[msg("The inputs that read an earlier step are out of order, or one is not a u64 amount of its own that the intent states as zero")]
    ChainInputInvalid,
    #[msg("No earlier step has the output, or another input reads the same amount")]
    ChainSourceMissing,
    #[msg("The earlier step adds no amount that the registry can measure for the output")]
    ChainSourceUnmeasured,
    #[msg("The step does not limit the outflow of the amount to the owner and the mint of the output")]
    ChainSinkMismatch,
    #[msg("An input that the interface declares a new account names a wallet, a payer, or an account with data or another owner")]
    NotNewAccount,
    #[msg("A version of the step is younger than the governing scope's minimum version age, and no older version is in its range")]
    VersionTooNew,
    #[msg("The builder's last deploy is younger than the governing scope's minimum version age")]
    BuilderTooNew,
    #[msg("The guard's config is not the account of this scope that the guard program created")]
    WrongGuardConfig,
    #[msg("The scope names the guard with another config")]
    GuardConfigDiffers,
    #[msg("The scope follows another scope, whose guards bind its wallet")]
    GuardOfFollowingScope,
    #[msg("A step calls a guard's schedule or cancel more than once, outside the interface of that call, or with another action than it states")]
    GuardCallDiffers,
    #[msg("The scope holds the most entries that it can. Remove one first")]
    TooManyScopeEntries,
    #[msg("The label book holds the most labels it can. Remove one first")]
    LabelBookFull,
    #[msg("Add at most 19 entries in one change")]
    TooManyAddedScopeEntries,
}
