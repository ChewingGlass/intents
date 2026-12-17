//! The snapshots and the version lock of the resolved documents (design sections 3.8 and 3.10).
//!
//! A document that changed since its locked head gets the next version by the computed rules:
//! an implementation whose `implements` names a higher major is a major, one whose signed parts
//! changed is a minor, and any other change is a patch. A generated interface whose inputs changed
//! is a major, and any other change is a minor. A written interface states its own version, so a
//! change to it with the same version is a finding. A locked head with no SHA-256 is a seed: the
//! document takes its version, and `intents compile` fills the SHA-256.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;
use sha2::{Digest, Sha256};

use intents_compiler::diagnostic::{Code, Diagnostic, Report};
use intents_compiler::{parse_version, Catalog};

use crate::lint::FileReport;
use crate::sources::{Lock, LockedHead};
use crate::tree::{same_value, Definition, Tree};

/// The parts of an implementation that a signer reads or that bind it.
const IMPLEMENTATION_FACETS: [&str; 5] = ["message", "applies", "postConditions", "implements", "inputs"];

/// A resolved document, as its snapshot holds it.
pub struct Resolved<'t> {
    pub definition: &'t Definition,
    pub id: String,
    pub version: String,
    value: Value,
}

pub fn resolved(tree: &Tree) -> Vec<Resolved<'_>> {
    tree.definitions
        .iter()
        .filter(|definition| tree.sourced.contains(&definition.path))
        .filter_map(|definition| {
            let value: Value = serde_json::from_str(&definition.text).ok()?;
            let field = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
            Some(Resolved { definition, id: field("id")?, version: field("version")?, value })
        })
        .collect()
}

impl Resolved<'_> {
    fn is_interface(&self) -> bool {
        self.value.get("kind").is_some_and(|kind| kind == "interface")
    }

    fn bytes<'c>(&self, catalog: &'c Catalog) -> Option<&'c [u8]> {
        let version = parse_version(&self.version).ok()?;
        let matches = |id: String, other| id == self.id && other == version;

        match self.is_interface() {
            true => catalog
                .interfaces()
                .find(|compiled| matches(compiled.id.to_string(), compiled.version))
                .map(|c| c.bytes.as_slice()),
            false => catalog
                .implementations()
                .find(|compiled| matches(compiled.id.to_string(), compiled.version))
                .map(|compiled| compiled.bytes.as_slice()),
        }
    }

    fn facets(&self) -> String {
        let keys: &[&str] = if self.is_interface() { &["inputs"] } else { &IMPLEMENTATION_FACETS };
        let parts: Vec<Value> = keys.iter().map(|key| self.value.get(*key).cloned().unwrap_or_default()).collect();

        hex_sha256(Value::Array(parts).to_string().as_bytes())
    }

    fn head(&self, catalog: &Catalog) -> Option<LockedHead> {
        let implements = self.value.get("implements").and_then(Value::as_str).unwrap_or_default().to_owned();
        let sha256 = hex_sha256(self.bytes(catalog)?);

        Some(LockedHead { version: self.version.clone(), sha256, implements, facets: self.facets() })
    }
}

fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The lock of each organization for the resolved documents of `tree`.
pub fn lock_of(tree: &Tree, catalog: &Catalog) -> BTreeMap<String, Lock> {
    resolved(tree).iter().fold(BTreeMap::new(), |mut locks, document| {
        let organization = document.id.split('/').next().unwrap_or_default().to_owned();
        if let Some(head) = document.head(catalog) {
            locks.entry(organization).or_insert_with(Lock::new).insert(document.id.clone(), head);
        }

        locks
    })
}

/// A document whose locked head has other bytes, and the version that it takes now.
pub struct VersionChange {
    pub id: String,
    pub version: String,
}

/// The next version of each resolved document that changed since its locked head. A written
/// interface that changed with the same version is an `Err`, as it must state a new version.
pub fn next_versions(tree: &Tree, catalog: &Catalog) -> Result<Vec<VersionChange>, String> {
    resolved(tree)
        .iter()
        .filter_map(|document| {
            let organization = document.id.split('/').next().unwrap_or_default();
            let locked =
                tree.sources.locks.get(organization)?.get(&document.id).filter(|head| !head.sha256.is_empty())?;
            let current = document.head(catalog)?;
            let unchanged = current.sha256 == locked.sha256 || document.version != locked.version;
            (!unchanged).then(|| next_version(document, locked, &current))
        })
        .collect()
}

fn next_version(document: &Resolved<'_>, locked: &LockedHead, current: &LockedHead) -> Result<VersionChange, String> {
    let generated = document.id.contains(".generated.");
    let facets_changed = current.facets != locked.facets;
    let level = match (document.is_interface(), generated, facets_changed) {
        (true, false, _) => return Err(format!("`{}` changed; state a new version", document.id)),
        (true, true, true) => Level::Major,
        (true, true, false) | (false, _, true) => Level::Minor,
        (false, _, false) => Level::Patch,
    };
    let level = match higher_interface_major(current, locked) {
        true => Level::Major,
        false => level,
    };

    Ok(VersionChange { id: document.id.clone(), version: level.after(&locked.version)? })
}

/// Whether `implements` names a higher interface major than the locked head's, as `^2` over `^1`.
fn higher_interface_major(current: &LockedHead, locked: &LockedHead) -> bool {
    let major = |range: &str| range.rsplit(['@', '^']).next()?.split('.').next()?.parse::<u16>().ok();

    major(&current.implements) > major(&locked.implements)
}

#[derive(Clone, Copy)]
enum Level {
    Major,
    Minor,
    Patch,
}

impl Level {
    fn after(self, version: &str) -> Result<String, String> {
        let parsed = parse_version(version)?;
        let [major, minor, patch] = [parsed.major.get(), parsed.minor.get(), parsed.patch.get()];
        let bump = |part: u16| part.checked_add(1).ok_or("the version is at its limit".to_owned());

        Ok(match self {
            Self::Major => format!("{}.0.0", bump(major)?),
            Self::Minor => format!("{major}.{}.0", bump(minor)?),
            Self::Patch => format!("{major}.{minor}.{}", bump(patch)?),
        })
    }
}

/// A finding for each snapshot that differs from its resolved document or has none, and for each
/// lock that differs from the resolved documents.
pub fn stale_reports<'t>(tree: &'t Tree, catalog: &Catalog) -> Vec<FileReport<'t>> {
    let stale = |path: &'t Path, text: &'t str, message: &str| FileReport {
        path,
        text,
        report: Report {
            diagnostics: vec![Diagnostic::new(Code::StaleSnapshot, "", message).help("run `intents compile`")],
            syntax: None,
        },
    };
    let documents = resolved(tree);

    let differing = documents.iter().filter_map(|document| {
        let snapshot = tree.snapshots.iter().find(|snapshot| snapshot.path == document.definition.path);
        let current = snapshot.is_some_and(|snapshot| same_value(&snapshot.text, &document.definition.text));
        (!current).then(|| stale(&document.definition.path, &document.definition.text, "the snapshot is not current"))
    });
    let orphans = tree.snapshots.iter().filter_map(|snapshot| {
        let produced = documents.iter().any(|document| document.definition.path == snapshot.path);
        (!produced).then(|| stale(&snapshot.path, &snapshot.text, "no source produces this snapshot"))
    });
    let locks = lock_of(tree, catalog);
    let lock_stale = locks.iter().filter(|(organization, lock)| tree.sources.locks.get(*organization) != Some(lock));
    let locks_report = lock_stale
        .filter_map(|_| documents.first())
        .map(|document| {
            stale(&document.definition.path, &document.definition.text, "versions.lock.json is not current")
        })
        .take(1);

    differing.chain(orphans).chain(locks_report).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use serde_json::Value;

    use intents_compiler::planned_instructions;

    use super::hex_sha256;
    use crate::lint::compile_tree;
    use crate::tree::{Kind, Tree};

    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/migration/planned.json");

    /// Each implementation's id, and the SHA-256 of what it plans: the planned instructions of a
    /// static or program recipe, or else the compiled bytes.
    fn corpus_digests() -> BTreeMap<String, String> {
        let tree = Tree::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../definitions")).unwrap();
        let catalog = compile_tree(&tree).catalog;

        tree.of_kind(Kind::Implementation)
            .filter_map(|definition| {
                let value: Value = serde_json::from_str(&definition.text).ok()?;
                let id = value.get("id")?.as_str()?.to_owned();
                let digest = match planned_instructions(&value, &catalog) {
                    Some(planned) => hex_sha256(planned.to_string().as_bytes()),
                    None => {
                        let version = intents_compiler::parse_version(value.get("version")?.as_str()?).ok()?;
                        let compiled =
                            catalog.implementations().find(|c| c.id.to_string() == id && c.version == version)?;
                        hex_sha256(&compiled.bytes)
                    }
                };
                Some((id, digest))
            })
            .collect()
    }

    /// Run once on the tree before a migration: `cargo test -p intents-cli -- --ignored write_planning_fixture`.
    #[test]
    #[ignore = "writes the fixture"]
    fn write_planning_fixture() {
        let text = serde_json::to_string_pretty(&corpus_digests()).unwrap();
        std::fs::create_dir_all(Path::new(FIXTURE).parent().unwrap()).unwrap();
        std::fs::write(FIXTURE, format!("{text}\n")).unwrap();
    }

    /// Every implementation plans what it planned before the move to program files: the same
    /// programs, accounts by address and role, and data bytes.
    #[test]
    fn every_implementation_plans_what_it_planned_before_the_migration() {
        let expected: BTreeMap<String, String> =
            serde_json::from_str(&std::fs::read_to_string(FIXTURE).unwrap()).unwrap();
        let actual = corpus_digests();
        let differing: Vec<&String> = expected.keys().filter(|id| actual.get(*id) != expected.get(*id)).collect();

        assert!(differing.is_empty(), "{differing:?}");
    }
}
