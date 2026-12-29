//! The definitions tree under one root. A dot in a name is a folder, and each part of a name starts
//! with a lowercase letter and holds only letters and digits, such as `proposeAddMember`.
//!
//! A document with one version is one file, `<organization>/<kind folder>/<name folders>.json`, such
//! as `solana.org/compiled/interfaces/vault/withdraw.json`. Its version is in the file, and it is the
//! head.
//! A document with several versions is a folder of `<version>.json` files. The registry settings of
//! a document are in the `index` key of one file, which [`crate::indexes`] reads.

use std::path::{Path, PathBuf};

use crate::error::CliError;
use crate::indexes::{index_files, IndexProblem};
use crate::sources::{read_lock, resolve_sources, SourceReport, Sources, LOCK_FILE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Interface,
    Implementation,
    Circuit,
}

impl Kind {
    /// The kind of the documents below `parts`, and the parts after its folder. `intents compile`
    /// writes interfaces and implementations below `compiled`. A person writes circuits.
    fn from_folder<'p>(parts: &'p [&'p str]) -> Option<(Self, &'p [&'p str])> {
        match parts {
            ["compiled", "interfaces", rest @ ..] => Some((Self::Interface, rest)),
            ["compiled", "implementations", rest @ ..] => Some((Self::Implementation, rest)),
            ["circuits", rest @ ..] => Some((Self::Circuit, rest)),
            _ => None,
        }
    }

    /// The folder below the organization folder that holds the documents of this kind.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Interface => "compiled/interfaces",
            Self::Implementation => "compiled/implementations",
            Self::Circuit => "circuits",
        }
    }
}

/// Where a file sits in the tree. The registry names a document by these parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position {
    pub organization: String,
    pub kind: Kind,
    pub name: String,
    /// The version that the file name states, in a folder of versions. A file of a document with
    /// one version states its version only inside.
    pub version: Option<String>,
}

impl Position {
    /// Reads a path relative to the root. A file at any other place is `None`.
    pub fn parse(relative: &Path) -> Option<Self> {
        let parts = parts(relative)?;
        let [organization, below @ ..] = parts.as_slice() else { return None };
        let (kind, [folders @ .., file]) = Kind::from_folder(below)? else { return None };
        // `index.json` held the settings before they moved into the documents.
        let stem = file.strip_suffix(".json").filter(|stem| *stem != "index")?;
        let organization = (*organization).to_owned();

        match stem.starts_with(|first: char| first.is_ascii_digit()) {
            true => Some(Self { organization, kind, name: name(folders)?, version: Some(stem.to_owned()) }),
            false => {
                let parts: Vec<&str> = folders.iter().copied().chain([stem]).collect();

                Some(Self { organization, kind, name: name(&parts)?, version: None })
            }
        }
    }

    pub fn id(&self) -> String {
        format!("{}/{}", self.organization, self.name)
    }

    /// The file or the folder that holds the document, such as
    /// `solana.org/compiled/interfaces/vault/withdraw.json`.
    pub fn place(&self) -> String {
        let folders = self.name.replace('.', "/");

        match self.version {
            Some(_) => format!("{}/{}/{folders}/", self.organization, self.kind.folder()),
            None => format!("{}/{}/{folders}.json", self.organization, self.kind.folder()),
        }
    }
}

fn parts(relative: &Path) -> Option<Vec<&str>> {
    relative.components().map(|component| component.as_os_str().to_str()).collect()
}

/// The dotted name of a document's parts, such as `kamino.vault.withdraw`.
fn name(parts: &[&str]) -> Option<String> {
    let is_part = |part: &&str| {
        part.starts_with(|first: char| first.is_ascii_lowercase()) && part.chars().all(|c| c.is_ascii_alphanumeric())
    };

    (!parts.is_empty() && parts.iter().all(is_part)).then(|| parts.join("."))
}

pub struct Definition {
    pub path: PathBuf,
    pub position: Position,
    pub text: String,
}

#[cfg(test)]
impl Definition {
    pub fn at(path: &str, text: &str) -> Self {
        Self { path: PathBuf::from(path), position: Position::parse(Path::new(path)).unwrap(), text: text.to_owned() }
    }
}

/// The registry settings of one document, from the `index` key of the file that holds them. `text`
/// is that object as JSON, with the head's version as `head`.
pub struct IndexFile {
    pub path: PathBuf,
    pub organization: String,
    pub kind: Kind,
    pub name: String,
    pub text: String,
}

/// A labels list of an organization, `<organization>/labels/<name folders>.json`, which suggests
/// values to UIs (`crate::labels`).
pub struct LabelsFile {
    pub path: PathBuf,
    pub organization: String,
    pub name: String,
    pub text: String,
}

/// The `organization.json` of an organization, which states its authority.
pub struct OrganizationFile {
    pub path: PathBuf,
    pub organization: String,
    pub text: String,
}

/// The `retired.json` of an organization, which names the documents that left its tree
/// (`crate::retired`).
pub struct RetiredFile {
    pub path: PathBuf,
    pub organization: String,
    pub text: String,
}

/// `ux-baseline.json` at the root, which holds the UX findings of published documents
/// (`crate::ux_baseline`).
pub struct UxBaselineFile {
    pub path: PathBuf,
    pub text: String,
}

/// Every JSON file under the root. A stray is a JSON file at no definition's place, which lint
/// reports so that a misplaced file never goes unchecked.
pub struct Tree {
    pub definitions: Vec<Definition>,
    pub indexes: Vec<IndexFile>,
    pub organizations: Vec<OrganizationFile>,
    pub retired: Vec<RetiredFile>,
    pub labels: Vec<LabelsFile>,
    pub strays: Vec<PathBuf>,
    pub ux_baseline: Option<UxBaselineFile>,
    /// The documents whose files do not say which one holds the settings or is the head.
    pub index_problems: Vec<IndexProblem>,
    /// The snapshots on disk, which `intents compile --check` compares with the resolved documents.
    pub snapshots: Vec<SnapshotFile>,
    pub sources: Sources,
    /// The places of the definitions that the sources resolved to.
    pub sourced: Vec<PathBuf>,
    /// The source files that did not resolve.
    pub source_reports: Vec<SourceReport>,
}

pub struct SnapshotFile {
    pub path: PathBuf,
    pub text: String,
}

impl Tree {
    pub fn read(root: &Path) -> Result<Self, CliError> {
        let mut definitions = Vec::new();
        let mut organizations = Vec::new();
        let mut retired = Vec::new();
        let mut labels = Vec::new();
        let mut strays = Vec::new();
        let mut ux_baseline = None;
        let mut sources = Sources::default();

        for path in json_files(root)? {
            let place = path.strip_prefix(root).ok().map(Place::parse).unwrap_or(Place::Stray);

            match place {
                Place::Program => sources.programs.push(path),
                Place::InterfaceGroup => sources.groups.push(path),
                Place::Lock { organization } => {
                    sources.locks.insert(organization, read_lock(&path, &read(&path)?)?);
                }
                Place::SourceSupport => {}
                Place::Organization { organization } => {
                    organizations.push(OrganizationFile { text: read(&path)?, path, organization });
                }
                Place::Retired { organization } => retired.push(RetiredFile { text: read(&path)?, path, organization }),
                Place::Labels { organization, name } => {
                    labels.push(LabelsFile { text: read(&path)?, path, organization, name });
                }
                Place::Definition(position) => definitions.push(Definition { text: read(&path)?, path, position }),
                Place::UxBaseline => ux_baseline = Some(UxBaselineFile { text: read(&path)?, path }),
                Place::Stray => strays.push(path),
            }
        }

        // In an organization with sources, each interface and implementation file is a snapshot. A
        // circuit has no source. A tree with no
        // sources, such as the devnet tree, holds its definitions as files.
        let has_sources = |path: &Path| {
            let organization = path.strip_prefix(root).ok().and_then(|relative| relative.components().next());
            sources.programs.iter().chain(&sources.groups).any(|source| {
                source.strip_prefix(root).ok().and_then(|relative| relative.components().next()) == organization
            })
        };
        let (files, kept): (Vec<Definition>, Vec<Definition>) = definitions
            .into_iter()
            .partition(|definition| definition.position.kind != Kind::Circuit && has_sources(&definition.path));
        let snapshots: Vec<SnapshotFile> =
            files.into_iter().map(|file| SnapshotFile { path: file.path, text: file.text }).collect();
        let mut definitions = kept;

        let interfaces: Vec<&Definition> =
            definitions.iter().filter(|definition| definition.position.kind == Kind::Interface).collect();
        let resolved = resolve_sources(root, &sources, &interfaces)?;
        let sourced = resolved.definitions.iter().map(|definition| definition.path.clone()).collect();
        definitions
            .extend(resolved.definitions.into_iter().map(|definition| with_snapshot_text(definition, &snapshots)));
        let found = index_files(&definitions);

        Ok(Self {
            definitions,
            indexes: found.files,
            organizations,
            retired,
            labels,
            strays,
            ux_baseline,
            index_problems: found.problems,
            snapshots,
            sources,
            sourced,
            source_reports: resolved.reports,
        })
    }

    pub fn of_kind(&self, kind: Kind) -> impl Iterator<Item = &Definition> {
        self.definitions.iter().filter(move |definition| definition.position.kind == kind)
    }

    pub fn organizations(&self) -> Vec<&str> {
        let mut organizations: Vec<&str> =
            self.definitions.iter().map(|definition| definition.position.organization.as_str()).collect();
        organizations.sort_unstable();
        organizations.dedup();

        organizations
    }
}

/// The definition with its snapshot's text when the snapshot holds the same value, so findings
/// point at the lines of the file on disk.
fn with_snapshot_text(definition: Definition, snapshots: &[SnapshotFile]) -> Definition {
    let current = snapshots
        .iter()
        .find(|snapshot| snapshot.path == definition.path && same_value(&snapshot.text, &definition.text));

    match current {
        Some(snapshot) => Definition { text: snapshot.text.clone(), ..definition },
        None => definition,
    }
}

/// Whether two JSON texts hold the same value, with object keys in any order.
pub fn same_value(left: &str, right: &str) -> bool {
    let parse = |text: &str| serde_json::from_str::<serde_json::Value>(text).ok();

    parse(left).is_some() && parse(left) == parse(right)
}

pub const UX_BASELINE: &str = "ux-baseline.json";
pub const RETIRED_FILE: &str = "retired.json";

/// What a file is, from where it sits: `<organization>/organization.json`, a labels list, or a
/// definition.
enum Place {
    Program,
    InterfaceGroup,
    Lock {
        organization: String,
    },
    /// A file that a program file reads: an include, an IDL, or the origin of a vendored IDL.
    SourceSupport,
    Organization {
        organization: String,
    },
    Retired {
        organization: String,
    },
    Labels {
        organization: String,
        name: String,
    },
    Definition(Position),
    UxBaseline,
    Stray,
}

impl Place {
    fn parse(relative: &Path) -> Self {
        match parts(relative).as_deref() {
            Some([UX_BASELINE]) => Self::UxBaseline,
            Some([organization, "organization.json"]) => {
                Self::Organization { organization: (*organization).to_owned() }
            }
            Some([organization, LOCK_FILE]) => Self::Lock { organization: (*organization).to_owned() },
            Some([organization, RETIRED_FILE]) => Self::Retired { organization: (*organization).to_owned() },
            Some([_, "programs", _, "program.json"]) => Self::Program,
            Some([_, "programs" | "idls", ..]) => Self::SourceSupport,
            Some([_, "interfaces", _]) => Self::InterfaceGroup,
            Some([organization, "labels", folders @ .., file]) => {
                let parts: Vec<&str> = folders.iter().copied().chain(file.strip_suffix(".json")).collect();

                match name(&parts) {
                    Some(name) => Self::Labels { organization: (*organization).to_owned(), name },
                    None => Self::Stray,
                }
            }
            _ => Position::parse(relative).map_or(Self::Stray, Self::Definition),
        }
    }
}

/// The JSON files under `root`, in path order. Hidden entries, such as `.git`, are skipped.
fn json_files(root: &Path) -> Result<Vec<PathBuf>, CliError> {
    let mut folders = vec![root.to_path_buf()];
    let mut files = Vec::new();

    while let Some(folder) = folders.pop() {
        for path in entries(&folder)? {
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "json") {
                files.push(path);
            }
        }
    }

    files.sort();

    Ok(files)
}

fn entries(folder: &Path) -> Result<Vec<PathBuf>, CliError> {
    let unreadable = |error: std::io::Error| format!("cannot read `{}`: {error}", folder.display());
    let paths = std::fs::read_dir(folder)
        .map_err(unreadable)?
        .map(|entry| entry.map(|entry| entry.path()).map_err(unreadable))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(paths.into_iter().filter(|path| !is_hidden(path)).collect())
}

fn is_hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

fn read(path: &Path) -> Result<String, CliError> {
    Ok(std::fs::read_to_string(path).map_err(|error| format!("cannot read `{}`: {error}", path.display()))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_position_from_the_path() {
        let one =
            Position::parse(Path::new("chewing.glass/compiled/implementations/system/token/transfer.json")).unwrap();
        let folder = Position::parse(Path::new("chewing.glass/compiled/interfaces/vault/withdraw/1.1.0.json")).unwrap();
        let circuit = Position::parse(Path::new("chewing.glass/circuits/privacyRings/confidential.json")).unwrap();

        assert_eq!(one.id(), "chewing.glass/system.token.transfer");
        assert_eq!(one.kind, Kind::Implementation);
        assert_eq!(one.version, None);
        assert_eq!(one.place(), "chewing.glass/compiled/implementations/system/token/transfer.json");
        assert_eq!(folder.id(), "chewing.glass/vault.withdraw");
        assert_eq!(folder.version.as_deref(), Some("1.1.0"));
        assert_eq!(folder.place(), "chewing.glass/compiled/interfaces/vault/withdraw/");
        assert_eq!((circuit.kind, circuit.id()), (Kind::Circuit, "chewing.glass/privacyRings.confidential".into()));
    }

    #[test]
    fn a_file_at_another_place_has_no_position() {
        [
            "chewing.glass/token.json",
            "chewing.glass/intents/token/transfer.json",
            "chewing.glass/interfaces/token/transfer.json",
            "chewing.glass/implementations/system/transfer.json",
            "chewing.glass/compiled/interfaces/1.0.0.json",
            "chewing.glass/compiled/interfaces/token.transfer.json",
            "chewing.glass/compiled/implementations/system-transfer.json",
            "chewing.glass/compiled/implementations/System/transfer.json",
            "chewing.glass/compiled/interfaces/token/transfer/index.json",
            "chewing.glass/organization.json",
        ]
        .iter()
        .for_each(|path| assert_eq!(Position::parse(Path::new(path)), None, "{path}"));
    }

    /// The document files under `<root>/<organization>/<kind folder>`, at any depth.
    fn document_files(root: &Path, kind: &str) -> usize {
        let organizations = std::fs::read_dir(root).unwrap().map(|organization| organization.unwrap().path());
        let mut folders: Vec<PathBuf> = organizations.map(|organization| organization.join(kind)).collect();
        let mut count: usize = 0;

        while let Some(folder) = folders.pop() {
            for path in std::fs::read_dir(&folder).into_iter().flatten().map(|entry| entry.unwrap().path()) {
                match path.is_dir() {
                    true => folders.push(path),
                    false => count = count.saturating_add(usize::from(path.extension().is_some_and(|e| e == "json"))),
                }
            }
        }

        count
    }

    #[test]
    fn reads_the_definitions_in_this_repository() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../definitions");
        let tree = Tree::read(&root).unwrap();
        let interfaces = document_files(&root, "compiled/interfaces");

        let others = document_files(&root, "compiled/implementations") + document_files(&root, "circuits");

        assert_eq!(tree.definitions.len(), interfaces + others);
        assert_eq!(tree.of_kind(Kind::Interface).count(), interfaces);
        let documents: std::collections::BTreeSet<_> =
            tree.definitions.iter().map(|definition| definition.position.place()).collect();
        assert_eq!(tree.indexes.len(), documents.len());
        assert!(tree.organizations().contains(&"chewing.glass"));
        assert!(tree.strays.is_empty());
        assert!(tree.index_problems.is_empty());
    }
}
