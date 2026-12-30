//! The snapshots and the version lock of the resolved documents (design sections 3.8 and 3.10).
//!
//! A document that changed since its locked head gets the next version by the computed rules
//! (`layouts.rs`). An implementation is a major when its `implements` names a higher major, when
//! its recipe changed, or when it moved, changed or dropped a postcondition. It is a minor when
//! another signed part changed, and a patch otherwise. A generated interface is a major when the
//! registry would refuse it in the same major, and a minor otherwise. A written interface states
//! its own version: a change with the same version is an error, and a new version in the same major
//! that the registry would refuse is a finding. A locked head with no SHA-256 is a seed: the
//! document takes its version, and `intents compile` fills the SHA-256.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;
use sha2::{Digest, Sha256};

use intents_compiler::diagnostic::{Code, Diagnostic, Report};
use intents_compiler::{parse_version, Catalog};

use crate::error::CliError;
use crate::layouts::{ImplementationLock, InterfaceLock, Layout};
use crate::lint::FileReport;
use crate::sources::{Lock, LockedHead};
use crate::tree::{same_value, Definition, Tree};

/// The parts of an implementation that a signer reads or that bind it. `restrictions` is a client
/// hint, so a change to it alone is a patch.
const IMPLEMENTATION_FACETS: [&str; 7] =
    ["message", "applies", "postConditions", "implements", "inputs", "accountKinds", "statedSigners"];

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

        let layout = match self.is_interface() {
            true => Layout::Interface(InterfaceLock::of(self.bytes(catalog)?)?),
            false => Layout::Implementation(ImplementationLock::of(&self.value)),
        };

        Some(LockedHead {
            version: self.version.clone(),
            sha256,
            implements,
            facets: self.facets(),
            layout: Some(layout),
        })
    }
}

fn hex_sha256(bytes: &[u8]) -> String {
    intents_client::json::hex(&Sha256::digest(bytes))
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
pub fn next_versions(tree: &Tree, catalog: &Catalog) -> Result<Vec<VersionChange>, CliError> {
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

fn next_version(document: &Resolved<'_>, locked: &LockedHead, current: &LockedHead) -> Result<VersionChange, CliError> {
    let generated = document.id.contains(".generated.");
    let facets_changed = current.facets != locked.facets;
    let level = match (document.is_interface(), generated, facets_changed) {
        (true, false, _) => return Err(format!("`{}` changed; state a new version", document.id).into()),
        _ if needs_major(locked, current) => Level::Major,
        (true, true, true) if locked.layout.is_none() => Level::Major,
        (true, true, _) | (false, _, true) => Level::Minor,
        (false, _, false) => Level::Patch,
    };

    Ok(VersionChange { id: document.id.clone(), version: level.after(&locked.version)? })
}

/// Whether `current` cannot share the major of `locked`, by their layouts and their `implements`.
fn needs_major(locked: &LockedHead, current: &LockedHead) -> bool {
    let by_layout = match (&locked.layout, &current.layout) {
        (Some(Layout::Interface(locked)), Some(Layout::Interface(current))) => locked.minor_successor(current).is_err(),
        (Some(Layout::Implementation(locked)), Some(Layout::Implementation(current))) => locked.needs_major(current),
        _ => false,
    };

    by_layout || higher_interface_major(current, locked)
}

/// A finding for each written interface whose new version shares the major of its locked head,
/// although the registry would refuse it there. The lock keeps the head, because `compile` refuses
/// to move it.
pub fn incompatible_reports<'t>(tree: &'t Tree, catalog: &Catalog) -> Vec<FileReport<'t>> {
    resolved(tree)
        .iter()
        .filter(|document| document.is_interface())
        .filter_map(|document| {
            let organization = document.id.split('/').next()?;
            let locked = tree.sources.locks.get(organization)?.get(&document.id)?;
            let Some(Layout::Interface(earlier)) = &locked.layout else { return None };
            let Some(Layout::Interface(later)) = document.head(catalog)?.layout else { return None };
            let (from, to) = (parse_version(&locked.version).ok()?, parse_version(&document.version).ok()?);
            if from.major != to.major || to <= from {
                return None;
            }

            let error = earlier.minor_successor(&later).err()?;
            let message = format!(
                "against {}@{}, {error}, so the registry refuses it in this major",
                document.id, locked.version
            );
            let diagnostic =
                Diagnostic::new(Code::IncompatibleVersion, "/version", message).help("state a new major version");
            let report = Report { diagnostics: vec![diagnostic], syntax: None };

            Some(FileReport { path: &document.definition.path, text: &document.definition.text, report })
        })
        .collect()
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
    fn after(self, version: &str) -> Result<String, CliError> {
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
    use std::path::Path;

    use serde_json::json;

    use super::*;
    use crate::lint::compile_tree;

    const ID: &str = "solana.org/program.release";

    /// A locked head of the same major and a lower minor, whose layout holds one more input than
    /// the current document. The current document then drops an input, which the registry refuses.
    #[test]
    fn a_written_interface_that_drops_an_input_in_its_major_is_a_finding() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../definitions");
        let mut tree = Tree::read(&root).unwrap();
        let catalog = compile_tree(&tree).catalog;
        let document = resolved(&tree).into_iter().find(|document| document.id == ID).unwrap();
        let current = document.head(&catalog).unwrap();
        let mut layout = serde_json::to_value(&current.layout).unwrap();
        layout["inputs"].as_array_mut().unwrap().push(json!({ "entry": "00", "optional": false }));
        let parsed = parse_version(&current.version).unwrap();
        let earlier = LockedHead {
            version: format!("{}.0.0", parsed.major.get()),
            layout: Some(serde_json::from_value(layout).unwrap()),
            ..current.clone()
        };
        assert_ne!(earlier.version, current.version, "the test needs a head above x.0.0");

        tree.sources.locks.get_mut("solana.org").unwrap().insert(ID.to_owned(), earlier);
        let reports = incompatible_reports(&tree, &catalog);

        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].report.codes(), [Code::IncompatibleVersion]);
    }
}
