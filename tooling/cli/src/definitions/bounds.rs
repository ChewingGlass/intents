//! The tree deploys to an empty registry. The registry publishes an implementation only when the
//! lowest version of its `implements` range is published, and a read binding resolves from the
//! lowest version of its range too. The tree must include that version, even when it has a newer head.

use std::collections::{BTreeSet, HashMap};

use serde_json::Value;

use intents_compiler::diagnostic::{Code, Diagnostic};

use crate::tree::Definition;

pub struct TreeVersions(HashMap<String, BTreeSet<String>>);

impl TreeVersions {
    pub fn of(definitions: &[Definition]) -> Self {
        let versions = definitions.iter().filter_map(|definition| {
            let value = serde_json::from_str::<Value>(&definition.text).ok()?;
            let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);

            Some((text("id")?, text("version")?))
        });

        let mut by_id = HashMap::<_, BTreeSet<_>>::new();
        for (id, version) in versions {
            by_id.entry(id).or_default().insert(version);
        }

        Self(by_id)
    }

    /// A finding for each range of `definition` whose lower bound the tree does not hold.
    pub fn findings(&self, definition: &Definition) -> Vec<Diagnostic> {
        let Ok(value) = serde_json::from_str::<Value>(&definition.text) else { return Vec::new() };
        let implements = value.get("implements").and_then(Value::as_str).map(|range| ("/implements".to_owned(), range));
        let bindings = value
            .get("reads")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(name, range)| Some((format!("/reads/{name}"), range.as_str()?)));

        implements.into_iter().chain(bindings).filter_map(|(pointer, range)| self.finding(&pointer, range)).collect()
    }

    fn finding(&self, pointer: &str, range: &str) -> Option<Diagnostic> {
        let (id, bound) = range.split_once('@')?;
        let held = self.0.get(id)?;
        let lowest = lower_bound(bound)?;

        if held.contains(&lowest) {
            return None;
        }

        let message = format!("`{range}` starts at {lowest}, which the tree must hold to deploy to an empty registry");
        let versions = held.iter().map(String::as_str).collect::<Vec<_>>().join(", ");

        Some(
            Diagnostic::new(Code::InvalidValue, pointer, message)
                .help(format!("versions of `{id}` in the tree: {versions}")),
        )
    }
}

/// `^1.1`, `~1.1`, or `1.1.0` as `1.1.0`.
fn lower_bound(bound: &str) -> Option<String> {
    let parts: Vec<&str> = bound.trim_start_matches(['^', '~', '=']).split('.').collect();

    match parts.as_slice() {
        [major] => Some(format!("{major}.0.0")),
        [major, minor] => Some(format!("{major}.{minor}.0")),
        [major, minor, patch] => Some(format!("{major}.{minor}.{patch}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(path: &str, text: &str) -> Definition {
        Definition::at(path, text)
    }

    #[test]
    fn a_bound_below_the_trees_version_is_a_finding() {
        let interface = definition(
            "chewing.glass/compiled/interfaces/vault/position.json",
            r#"{ "id": "chewing.glass/vault.position", "version": "1.2.0" }"#,
        );
        let implementation = |range: &str| {
            definition(
                "chewing.glass/compiled/implementations/kamino/vault/position.json",
                &format!(
                    r#"{{ "id": "chewing.glass/kamino.vault.position", "version": "1.0.0", "implements": "{range}" }}"#
                ),
            )
        };
        let versions = TreeVersions::of(&[interface]);

        assert_eq!(versions.findings(&implementation("chewing.glass/vault.position@^1.2")).len(), 0);
        assert_eq!(versions.findings(&implementation("chewing.glass/vault.position@^1.1")).len(), 1);
        let [finding] = versions.findings(&implementation("chewing.glass/vault.position@^1")).try_into().unwrap();
        assert_eq!(finding.pointer, "/implements");
    }

    #[test]
    fn a_bound_can_name_an_older_version_in_the_tree() {
        let interface = |version| {
            definition(
                &format!("chewing.glass/compiled/interfaces/vault/position/{version}.json"),
                &format!(r#"{{ "id": "chewing.glass/vault.position", "version": "{version}" }}"#),
            )
        };
        let implementation = definition(
            "chewing.glass/compiled/implementations/kamino/vault/position.json",
            r#"{ "implements": "chewing.glass/vault.position@^1" }"#,
        );
        let versions = TreeVersions::of(&[interface("1.0.0"), interface("2.0.0")]);

        assert!(versions.findings(&implementation).is_empty());
    }

    #[test]
    fn a_read_binding_names_the_version_that_the_tree_holds() {
        let read = definition(
            "chewing.glass/compiled/implementations/squads/v4/storedIntent.json",
            r#"{ "id": "chewing.glass/squads.v4.storedIntent", "version": "2.0.0" }"#,
        );
        let vote = definition(
            "chewing.glass/compiled/implementations/squads/v4/approve.json",
            r#"{ "id": "chewing.glass/squads.v4.approve", "version": "1.2.0",
                 "reads": { "stored": "chewing.glass/squads.v4.storedIntent@^1" } }"#,
        );

        let [finding] = TreeVersions::of(&[read]).findings(&vote).try_into().unwrap();
        assert_eq!(finding.pointer, "/reads/stored");
    }
}
