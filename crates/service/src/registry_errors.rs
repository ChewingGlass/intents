//! The registry's errors by their Anchor code. `build.rs` generates the table from `RegistryError`
//! in `programs/registry/src/error.rs`.

use sdp_intents_client::json::base58;
use sdp_intents_spec::REGISTRY_PROGRAM;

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

/// The error of the registry's own failure line in a simulation's logs. Another program, such as the
/// bunker, numbers its errors from 6000 too, so a code counts only on the registry's line.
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
            registry_error(6054),
            Some(&RegistryErrorText { name: "LabelTaken", message: "The list holds this label for another address" })
        );
        assert_eq!(registry_error(5999), None);
        assert_eq!(registry_error(6000 + u32::try_from(ERRORS.len()).unwrap_or(u32::MAX)), None);
    }

    #[test]
    fn a_refusal_counts_only_the_registrys_own_failure_line() {
        let registry = base58(&REGISTRY_PROGRAM);
        let logs = |program: &str| {
            vec![
                format!("Program {program} invoke [2]"),
                "Program log: add_labels: the list holds \"bnkr\", in some case, for another address".to_owned(),
                format!("Program {program} failed: custom program error: 0x17a6"),
            ]
        };

        assert_eq!(registry_refusal(&logs(&registry)).map(|error| error.name), Some("LabelTaken"));
        assert_eq!(registry_refusal(&logs("BunkEknzYbuj2hSwqbLbcpMdF5WuaMqUfQXqmCjqheeC")), None);
    }
}
