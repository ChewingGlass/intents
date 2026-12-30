//! The registry's errors by their Anchor code. `build.rs` generates the table from `RegistryError`
//! in `programs/core/registry/src/error.rs`.

use crate::error_text::{error_at, ErrorText};

/// Anchor's first custom error code.
const FIRST_CODE: u32 = 6000;
const ERRORS: &[ErrorText] = include!(concat!(env!("OUT_DIR"), "/registry_errors.rs"));

pub fn registry_error(code: u32) -> Option<&'static ErrorText> {
    error_at(ERRORS, FIRST_CODE, code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_follows_the_enum_from_6000() {
        assert_eq!(registry_error(6000).map(|error| error.name), Some("BadName"));
        assert_eq!(
            registry_error(6040),
            Some(&ErrorText { name: "LabelTaken", message: "The list holds this label for another address" })
        );
        assert_eq!(registry_error(5999), None);
        assert_eq!(registry_error(6000 + u32::try_from(ERRORS.len()).unwrap_or(u32::MAX)), None);
    }

    /// Clients and indexers name an error by its code. A change to this list is a deliberate break of them.
    const PINNED_NAMES: [&str; 93] = [
        "BadName",
        "WrongNameHash",
        "WrongAuthority",
        "WrongAccount",
        "WrongIndexKind",
        "WrongBuffer",
        "OutOfBuffer",
        "DocumentTooLarge",
        "WrongDocumentHash",
        "BadDocument",
        "WrongDocumentId",
        "InterfaceVersionNotPublished",
        "AlreadyPublished",
        "VersionNotPublished",
        "RemovesHead",
        "AlreadyApproved",
        "NotApproved",
        "RecipeRefused",
        "WrongRecipeAccount",
        "RegistryInstructionInSpan",
        "WrongInstruction",
        "BadBuilderResult",
        "VersionRemoved",
        "WrongGuardedAccounts",
        "AssertionsRefused",
        "WrongOutputs",
        "ProgramNotListed",
        "WrongRecipeKind",
        "WrongCluster",
        "OrganizationsGated",
        "NotUpgradeAuthority",
        "IntentExpired",
        "WrongReplacement",
        "PostconditionFailed",
        "UnexpectedSigner",
        "BadMessage",
        "WrongNestedIntent",
        "NestedCallDiffers",
        "NestedIntent",
        "BadLabel",
        "LabelTaken",
        "TooManyKinds",
        "UnknownLabel",
        "WrongLabelBook",
        "UnevenLabels",
        "IncompatibleVersion",
        "FeePayerNamed",
        "UncheckedOutput",
        "InterfaceNotResolved",
        "DefinitionPaused",
        "NotPauseAuthority",
        "AmbiguousMessage",
        "UnprintedInput",
        "BuilderDeployment",
        "BuilderPinExists",
        "NotPauseAdmin",
        "OutOfScope",
        "InvalidScope",
        "ScopeLocked",
        "InvalidScopeLimit",
        "ScopeGuardUnavailable",
        "ScopeChangeNotReady",
        "NoSteps",
        "WrongStepAccounts",
        "ScopeMissing",
        "WrongResultAccount",
        "RentCapExceeded",
        "PrincipalNotSigner",
        "RelayFeeInvalid",
        "WrongGuardAccounts",
        "RunsDirect",
        "NotDirect",
        "DirectDiffers",
        "GuardedDirect",
        "WrongBundleForm",
        "TextTooLong",
        "ReservedAccountInSpan",
        "UnpinnedDirectBuilder",
        "ChainNotAllowed",
        "ChainInputInvalid",
        "ChainSourceMissing",
        "ChainSourceUnmeasured",
        "ChainSinkMismatch",
        "NotNewAccount",
        "VersionTooNew",
        "BuilderTooNew",
        "WrongGuardConfig",
        "GuardConfigDiffers",
        "GuardOfFollowingScope",
        "GuardCallDiffers",
        "TooManyScopeEntries",
        "LabelBookFull",
        "TooManyAddedScopeEntries",
    ];

    #[test]
    fn every_code_is_pinned_by_name() {
        let names: Vec<&str> = ERRORS.iter().map(|error| error.name).collect();

        assert_eq!(names, PINNED_NAMES);
    }
}
