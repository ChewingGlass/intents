//! The registry's errors by their Anchor code. `build.rs` generates the table from `RegistryError`
//! in `programs/core/registry/src/error.rs`.

use intents_client::json::base58;
use intents_spec::REGISTRY_PROGRAM;

#[derive(Debug, PartialEq, Eq)]
pub struct RegistryErrorText {
    pub name: &'static str,
    pub message: &'static str,
}

/// Anchor's first custom error code.
const FIRST_CODE: u32 = 6000;
const ERRORS: &[RegistryErrorText] = include!(concat!(env!("OUT_DIR"), "/registry_errors.rs"));

pub fn registry_error(code: u32) -> Option<&'static RegistryErrorText> {
    ERRORS.get(usize::try_from(code.checked_sub(FIRST_CODE)?).ok()?)
}

/// The error of the registry's own failure line in a simulation's logs. Another program numbers its
/// errors from 6000 too, so a code counts only on the registry's line.
pub fn registry_refusal(logs: &[String]) -> Option<&'static RegistryErrorText> {
    let failed = format!("Program {} failed: custom program error: 0x", base58(&REGISTRY_PROGRAM));

    logs.iter()
        .find_map(|line| line.strip_prefix(&failed))
        .and_then(|code| u32::from_str_radix(code, 16).ok())
        .and_then(registry_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_follows_the_enum_from_6000() {
        assert_eq!(registry_error(6000).map(|error| error.name), Some("BadName"));
        assert_eq!(
            registry_error(6041),
            Some(&RegistryErrorText { name: "LabelTaken", message: "The list holds this label for another address" })
        );
        assert_eq!(registry_error(5999), None);
        assert_eq!(registry_error(6000 + u32::try_from(ERRORS.len()).unwrap_or(u32::MAX)), None);
    }

    /// Clients and indexers name an error by its code. A change to this list is a deliberate break of them.
    const PINNED_NAMES: [&str; 86] = [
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
        "WrongStoredMessage",
        "BadLabel",
        "LabelTaken",
        "TooManyKinds",
        "UnknownLabel",
        "WrongLabelHint",
        "UnevenLabels",
        "IncompatibleVersion",
        "PayerOutsideFunderSlot",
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
        "FollowsChain",
        "RunsDirect",
        "NotDirect",
        "DirectDiffers",
        "GuardedDirect",
        "WrongBundleForm",
        "TextDiffers",
        "ReservedAccountInSpan",
        "UnpinnedDirectBuilder",
        "ChainNotAllowed",
        "ChainInputInvalid",
        "ChainSourceMissing",
        "ChainSourceUnbounded",
        "ChainAmountBelowMinimum",
        "ChainSinkMismatch",
    ];

    #[test]
    fn every_code_is_pinned_by_name() {
        let names: Vec<&str> = ERRORS.iter().map(|error| error.name).collect();

        assert_eq!(names, PINNED_NAMES);
    }

    #[test]
    fn a_refusal_counts_only_the_registrys_own_failure_line() {
        let registry = base58(&REGISTRY_PROGRAM);
        let logs = |program: &str| {
            vec![
                format!("Program {program} invoke [2]"),
                "Program log: add_labels: the list holds \"bnkr\", in some case, for another address".to_owned(),
                format!("Program {program} failed: custom program error: 0x1799"),
            ]
        };

        assert_eq!(registry_refusal(&logs(&registry)).map(|error| error.name), Some("LabelTaken"));
        assert_eq!(registry_refusal(&logs("BunkEknzYbuj2hSwqbLbcpMdF5WuaMqUfQXqmCjqheeC")), None);
    }
}
