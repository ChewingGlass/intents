//! The source files of an organization and the documents that they resolve to.
//!
//! An organization's sources are its interface group files, `<organization>/interfaces/<theme>.json`,
//! and its program files, `<organization>/programs/<program>/program.json`. Each document that they
//! resolve to has a snapshot at the place of its id below `<organization>/compiled`, which
//! `intents compile` writes and `intents compile --check` compares by value. In an organization with sources, every document
//! file is a snapshot. A document that states no `version` takes the version that
//! `<organization>/versions.lock.json` holds for its id, or `1.0.0`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use intents_compiler::diagnostic::Report;
use intents_compiler::{idl_texts, resolve_interface_group, resolve_program, Catalog, ProgramText, ResolvedDocument};

use crate::error::CliError;
use crate::lint::publisher;
use crate::tree::{Definition, Kind, Position};

pub const LOCK_FILE: &str = "versions.lock.json";

/// A source file that did not resolve, with its findings.
pub struct SourceReport {
    pub path: PathBuf,
    pub text: String,
    pub report: Report,
}

/// One head in the lock: its version, the SHA-256 of its bytes, the interface range that it
/// implements, and the SHA-256 of the parts that a signer reads or that bind it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedHead {
    pub version: String,
    pub sha256: String,
    pub implements: String,
    pub facets: String,
    /// What a later version must keep to stay in this major. A lock from before it holds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<crate::layouts::Layout>,
}

pub type Lock = BTreeMap<String, LockedHead>;

/// The lock that `text` holds. A lock that does not parse is an error, because a lock read as
/// empty gives each changed document a version that the registry already holds.
pub fn read_lock(path: &Path, text: &str) -> Result<Lock, CliError> {
    serde_json::from_str(text).map_err(|error| format!("{}: {error}", path.display()).into())
}

pub fn lock_text(lock: &Lock) -> Result<String, CliError> {
    let text = serde_json::to_string_pretty(lock)?;

    Ok(format!("{text}\n"))
}

/// The source files of the tree, by kind.
#[derive(Default)]
pub struct Sources {
    pub groups: Vec<PathBuf>,
    pub programs: Vec<PathBuf>,
    pub locks: BTreeMap<String, Lock>,
}

/// The documents of every source, as definitions at their snapshots' places, and the sources that
/// did not resolve.
pub struct Resolved {
    pub definitions: Vec<Definition>,
    pub reports: Vec<SourceReport>,
}

/// Resolves every group, then every program file against a catalog of the interfaces so far, so an
/// entry can bind an interface's optional inputs.
pub fn resolve_sources(root: &Path, sources: &Sources, interfaces: &[&Definition]) -> Result<Resolved, CliError> {
    let mut reports = Vec::new();
    let groups = sources.groups.iter().map(|path| resolved(path, &mut reports, resolve_interface_group));
    let group_documents: Vec<ResolvedDocument> =
        groups.collect::<Result<Vec<_>, CliError>>()?.into_iter().flatten().flatten().collect();

    let mut catalog = Catalog::default();
    let texts: Vec<String> = interfaces
        .iter()
        .map(|definition| definition.text.clone())
        .chain(group_documents.iter().map(|document| document.value.to_string()))
        .collect();
    for text in &texts {
        let organization = text_id(text).and_then(|id| id.split('/').next().map(str::to_owned)).unwrap_or_default();
        catalog = catalog.with_publisher(&organization, publisher(&organization));
    }

    for _ in 0..3 {
        texts.iter().for_each(|text| drop(catalog.compile_interface(text)));
    }

    let programs = sources
        .programs
        .iter()
        .map(|path| resolved(path, &mut reports, |program| resolve_program(program, &idl_texts(program)?, &catalog)));
    let programs = programs.collect::<Result<Vec<_>, CliError>>()?;
    let documents = group_documents.into_iter().chain(programs.into_iter().flatten().flatten());

    let definitions = documents.filter_map(|document| definition(root, document, &sources.locks)).collect();

    Ok(Resolved { definitions, reports })
}

fn resolved(
    path: &Path,
    reports: &mut Vec<SourceReport>,
    resolve: impl Fn(ProgramText<'_>) -> Result<Vec<ResolvedDocument>, Report>,
) -> Result<Option<Vec<ResolvedDocument>>, CliError> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;

    Ok(resolve(ProgramText { text: &text, path: Some(path) })
        .map_err(|report| reports.push(SourceReport { path: path.to_path_buf(), text: text.clone(), report }))
        .ok())
}

/// The definition of a resolved document at its snapshot's place, with its version from the lock
/// when the source states none.
fn definition(root: &Path, document: ResolvedDocument, locks: &BTreeMap<String, Lock>) -> Option<Definition> {
    let mut value = document.value;
    apply_lock(&mut value, &document.written, locks);
    let id = value.get("id")?.as_str()?.to_owned();
    let (organization, name) = id.split_once('/')?;

    let kind = if value.get("kind")?.as_str()? == "interface" { Kind::Interface } else { Kind::Implementation };
    let relative = PathBuf::from(organization).join(kind.folder()).join(format!("{}.json", name.replace('.', "/")));
    let position = Position::parse(&relative)?;

    let text = format!("{}\n", serde_json::to_string_pretty(&value).ok()?);
    Some(Definition { path: root.join(relative), position, text })
}

/// The locked versions in a resolved document: its own version when the source states none, the
/// major of the generated interface that it implements, and the implementation version that a
/// generated interface approves.
fn apply_lock(value: &mut Value, written: &[String], locks: &BTreeMap<String, Lock>) {
    let locked = |id: &str| {
        let organization = id.split('/').next().unwrap_or_default();
        locks.get(organization).and_then(|lock| lock.get(id)).map(|head| head.version.clone())
    };
    let is_written = |key: &str| written.iter().any(|written| written == key);
    let id = value.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();

    if let (false, Some(version)) = (is_written("version"), locked(&id)) {
        value["version"] = Value::from(version);
    }

    let implements = value.get("implements").and_then(Value::as_str).and_then(|range| range.split_once('@'));
    let generated = implements.filter(|(interface, _)| interface.contains(".generated.") && !is_written("implements"));
    if let Some(major) = generated.and_then(|(interface, _)| Some((interface.to_owned(), locked(interface)?))) {
        let (interface, version) = major;
        value["implements"] = Value::from(format!("{interface}@^{}", version.split('.').next().unwrap_or("1")));
    }

    let approvals =
        value.pointer_mut("/index/approvals").and_then(Value::as_object_mut).filter(|_| id.contains(".generated."));
    for (implementation, versions) in approvals.into_iter().flatten() {
        if let Some(version) = locked(implementation) {
            *versions = json!([version]);
        }
    }
}

fn text_id(text: &str) -> Option<String> {
    serde_json::from_str::<Value>(text).ok()?.get("id")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = include_str!("../../../../definitions/ore.com/versions.lock.json");

    #[test]
    fn a_lock_writes_back_its_own_bytes_and_a_broken_lock_is_an_error() {
        let path = Path::new(LOCK_FILE);

        assert_eq!(lock_text(&read_lock(path, LOCK).unwrap()).unwrap(), LOCK);
        assert!(read_lock(path, "").is_err());
        assert!(read_lock(path, r#"{ "ore.com/miner.claim": { "version": "1.0.0" } }"#).is_err());
    }
}
