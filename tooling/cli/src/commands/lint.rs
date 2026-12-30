//! `intents lint`: compiles every definition under the root, and reports the findings.
//!
//! Interfaces compile first, so that implementations can name them. Until the registry exists,
//! every organization gets a placeholder address, which changes no finding.

use std::path::{Path, PathBuf};

use serde_json::Value;

use intents_compiler::diagnostic::{Code, Diagnostic, Report};
use intents_compiler::Catalog;
use intents_spec::Address;

use crate::bounds::TreeVersions;
use crate::called_programs::unnamed_program_reports;
use crate::error::CliError;
use crate::labels::LabelsList;
use crate::output::{self, Format};
use crate::review::builder_warnings;
use crate::settings::{check_references, read_index, read_organization, read_settings, TreeSettings};
use crate::tree::{Definition, Kind, Tree};
use crate::ux_baseline::{ux_reports, UxLevel};

#[derive(clap::Args)]
pub struct LintArgs {
    /// Files or folders to report on. Every definition under the root still compiles, so that an
    /// implementation can name an interface outside these paths.
    paths: Vec<PathBuf>,

    /// The folder that holds `<organization>/<kind>/<name folders>.json`.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,

    #[arg(long, value_enum, default_value_t = Format::Human)]
    format: Format,

    /// Reports the UX findings that `ux-baseline.json` holds for published documents too.
    #[arg(long)]
    all_ux: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Clean,
    Findings,
}

/// The findings for one file. A file with no findings has no `FileReport`.
pub struct FileReport<'t> {
    pub path: &'t Path,
    pub text: &'t str,
    pub report: Report,
}

pub fn run(args: &LintArgs) -> Result<Outcome, CliError> {
    let tree = Tree::read(&args.root)?;
    let scope = Scope::new(&args.root, &args.paths)?;

    let level = if args.all_ux { UxLevel::All } else { UxLevel::Baseline };
    let linted = lint(&tree, level);

    let reports: Vec<FileReport<'_>> =
        linted.reports.into_iter().filter(|report| scope.contains(report.path)).collect();
    let warnings: Vec<FileReport<'_>> =
        linted.warnings.into_iter().filter(|report| scope.contains(report.path)).collect();
    let strays: Vec<&Path> = tree.strays.iter().map(PathBuf::as_path).filter(|path| scope.contains(path)).collect();
    let checked = tree.definitions.iter().filter(|definition| scope.contains(&definition.path)).count();
    let is_definition = |path: &Path| tree.definitions.iter().any(|definition| definition.path == path);
    let failed = linted.uncompiled.iter().filter(|path| is_definition(path) && scope.contains(path)).count();

    let blocked = !reports.is_empty() || !strays.is_empty();
    let warned = warnings.len();
    let findings: Vec<FileReport<'_>> = reports.into_iter().chain(warnings).collect();

    print!("{}", output::render(args.format, &findings, &strays));
    eprintln!("{} of {checked} definitions compiled", checked.saturating_sub(failed));

    if warned > 0 {
        eprintln!("{warned} definitions have warnings, which a reviewer checks before approving");
    }

    if linted.ux_held > 0 {
        eprintln!("ux-baseline.json holds {} UX findings of published documents; --all-ux shows them", linted.ux_held);
    }

    Ok(if blocked { Outcome::Findings } else { Outcome::Clean })
}

/// The findings of a tree, the warnings that block nothing, its catalog, the files that did not
/// compile, and how many UX findings the baseline holds.
pub struct Linted<'t> {
    pub reports: Vec<FileReport<'t>>,
    pub warnings: Vec<FileReport<'t>>,
    pub catalog: Catalog,
    pub uncompiled: Vec<PathBuf>,
    pub ux_held: usize,
}

/// The findings of every definition, organization file, index file, and the UX baseline of the
/// tree. A definition that does not compile has no UX finding.
pub fn lint(tree: &Tree, level: UxLevel) -> Linted<'_> {
    let compiled = compile_tree(tree);
    let settings = settings_reports(tree, &compiled.catalog);
    let uncompiled: Vec<PathBuf> = compiled.reports.iter().map(|report| report.path.to_path_buf()).collect();
    let ux = ux_reports(tree, &uncompiled, level);
    let warnings = builder_warnings(tree, &uncompiled);
    let sources = tree.source_reports.iter().map(|source| FileReport {
        path: &source.path,
        text: &source.text,
        report: source.report.clone(),
    });
    let snapshots = crate::snapshots::stale_reports(tree, &compiled.catalog);
    let incompatible = crate::snapshots::incompatible_reports(tree, &compiled.catalog);
    let unnamed_programs = unnamed_program_reports(tree, &compiled.catalog);

    let reports = compiled
        .reports
        .into_iter()
        .chain(settings)
        .chain(ux.reports)
        .chain(sources)
        .chain(snapshots)
        .chain(incompatible)
        .chain(unnamed_programs)
        .collect();

    Linted { reports, warnings, catalog: compiled.catalog, uncompiled, ux_held: ux.held }
}

/// A tree that passes every check of `lint`, with what a publish reads from it. Only [`check`]
/// builds one, so a command that publishes runs the same checks as `lint`.
pub struct CheckedTree {
    catalog: Catalog,
    settings: TreeSettings,
    lists: Vec<LabelsList>,
}

impl CheckedTree {
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn settings(&self) -> &TreeSettings {
        &self.settings
    }

    pub fn lists(&self) -> &[LabelsList] {
        &self.lists
    }
}

/// What `lint` reports about a tree that [`check`] refuses, or a file that passed `lint` and does
/// not read.
pub enum Findings<'t> {
    Files { reports: Vec<FileReport<'t>>, strays: Vec<&'t Path> },
    Unread(String),
}

impl Findings<'_> {
    pub fn render(&self, format: Format) -> String {
        match self {
            Self::Files { reports, strays } => output::render(format, reports, strays),
            Self::Unread(message) => format!("{message}\n"),
        }
    }
}

/// The tree, when `lint` reports nothing about it: no finding in a definition, an organization
/// file, an index, a labels list, or the UX baseline, no UX finding that the baseline does not
/// hold, and no file at a place that holds no definition.
pub fn check(tree: &Tree) -> Result<CheckedTree, Findings<'_>> {
    let Linted { reports, warnings, catalog, .. } = lint(tree, UxLevel::Baseline);
    let stubs = warnings.into_iter().filter(|warning| warning.report.codes().contains(&Code::StubMessage));
    let reports: Vec<FileReport<'_>> = reports.into_iter().chain(stubs).collect();
    let strays: Vec<&Path> = tree.strays.iter().map(PathBuf::as_path).collect();

    if !reports.is_empty() || !strays.is_empty() {
        return Err(Findings::Files { reports, strays });
    }

    let settings = read_settings(tree).map_err(|error| Findings::Unread(error.to_string()))?;
    let lists = tree
        .labels
        .iter()
        .map(|file| {
            crate::labels::read_list(file)
                .map_err(|_| Findings::Unread(format!("`{}` does not read", file.path.display())))
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(CheckedTree { catalog, settings, lists })
}

/// Every definition of a tree, compiled into one catalog, with the findings of the files that did
/// not compile.
pub struct CompiledTree<'t> {
    pub catalog: Catalog,
    pub reports: Vec<FileReport<'t>>,
}

/// The organization's registry account, which publishes its documents. A name that has no address
/// gets the default one, and the registry refuses it.
pub fn publisher(organization: &str) -> Address {
    intents_registry_client::organization_address(organization).unwrap_or_default()
}

pub fn compile_tree(tree: &Tree) -> CompiledTree<'_> {
    let mut catalog = tree.organizations().into_iter().fold(Catalog::default(), |catalog, organization| {
        catalog.with_publisher(organization, publisher(organization))
    });

    let mut reports = Vec::new();
    let versions = TreeVersions::of(&tree.definitions);

    for definition in tree.of_kind(Kind::Circuit) {
        let report = catalog.compile_circuit(&definition.text).err().unwrap_or_default();
        reports.push(with_position_findings(definition, report, &versions));
    }

    // An interface names the read interfaces that fill its inputs, so the reads compile first.
    let (reads, writes): (Vec<&Definition>, Vec<&Definition>) =
        tree.of_kind(Kind::Interface).partition(|definition| is_read(&definition.text));
    let read_ids: Vec<String> = reads.iter().filter_map(|definition| stated(&definition.text, "/id")).collect();

    for definition in reads.into_iter().chain(writes) {
        let report = catalog.compile_interface(&definition.text).err().unwrap_or_default();
        reports.push(with_position_findings(definition, report, &versions));
    }

    // An implementation binds the implementations of its interface's reads, so each compiles after
    // them.
    let (served_reads, writes): (Vec<&Definition>, Vec<&Definition>) =
        tree.of_kind(Kind::Implementation).partition(|definition| serves_read(&definition.text, &read_ids));

    let mut compiled = Vec::new();

    for definition in served_reads.into_iter().chain(writes) {
        let report = catalog.compile_implementation(&definition.text).err().unwrap_or_default();
        if report.is_empty() {
            compiled.push(definition);
        }

        reports.push(with_position_findings(definition, report, &versions));
    }

    // A sample intent can state an intent of another implementation, so the samples render after
    // every implementation compiled.
    for definition in compiled {
        let report = round_trip_report(&catalog, definition);
        reports.push(FileReport { path: &definition.path, text: &definition.text, report });
    }

    CompiledTree { catalog, reports: reports.into_iter().filter(|report| !report.report.is_empty()).collect() }
}

/// A finding when the implementation's message reads back another value than a sample intent holds.
fn round_trip_report(catalog: &Catalog, definition: &Definition) -> Report {
    let Err(message) = crate::round_trip::check(catalog, &definition.text) else { return Report::default() };
    let diagnostic = Diagnostic::new(Code::NotInjective, "/message", message.to_string())
        .help("make each value end where a reader can see it end, as `ambiguousTemplate` describes");

    Report { diagnostics: vec![diagnostic], syntax: None }
}

pub(crate) fn is_read(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .is_some_and(|value| value.get("read").and_then(serde_json::Value::as_bool) == Some(true))
}

/// The string at `pointer` in a definition's JSON.
pub(crate) fn stated(text: &str, pointer: &str) -> Option<String> {
    let value = serde_json::from_str::<serde_json::Value>(text).ok()?;

    value.pointer(pointer).and_then(serde_json::Value::as_str).map(str::to_owned)
}

/// Whether the implementation implements one of the read interfaces `read_ids`.
pub(crate) fn serves_read(text: &str, read_ids: &[String]) -> bool {
    let implements = stated(text, "/implements").unwrap_or_default();
    let id = implements.split('@').next().unwrap_or_default();

    read_ids.iter().any(|read| read == id)
}

fn with_position_findings<'d>(
    definition: &'d Definition,
    mut report: Report,
    versions: &TreeVersions,
) -> FileReport<'d> {
    report.diagnostics.extend(position_findings(definition));
    report.diagnostics.extend(versions.findings(definition));

    FileReport { path: &definition.path, text: &definition.text, report }
}

/// The findings of each organization file, each document's `index` and each `retired.json`: its
/// own, and the documents that it names. An index finding points into the file that holds `index`.
fn settings_reports<'t>(tree: &'t Tree, catalog: &Catalog) -> Vec<FileReport<'t>> {
    let organizations = tree.organizations.iter().filter_map(|file| {
        read_organization(file).err().map(|report| FileReport { path: &file.path, text: &file.text, report })
    });
    let indexes = tree.indexes.iter().filter_map(|file| {
        let report = match read_index(file) {
            Ok(settings) => Report { diagnostics: check_references(&settings, catalog), syntax: None },
            Err(report) => report,
        };

        let holder = tree.definitions.iter().find(|definition| definition.path == file.path)?;
        let diagnostics = report.diagnostics.into_iter().map(|finding| Diagnostic {
            pointer: match finding.pointer.as_str() {
                "/head" => "/version".to_owned(),
                pointer => format!("/index{pointer}"),
            },
            ..finding
        });
        let report = Report { diagnostics: diagnostics.collect(), syntax: report.syntax };

        (!report.is_empty()).then_some(FileReport { path: &file.path, text: &holder.text, report })
    });
    let problems = tree.index_problems.iter().map(|problem| FileReport {
        path: &problem.path,
        text: &problem.text,
        report: Report {
            diagnostics: vec![Diagnostic::new(Code::InvalidValue, "", problem.message.clone())],
            syntax: None,
        },
    });

    let lists = tree.labels.iter().filter_map(|file| {
        crate::labels::read_list(file).err().map(|report| FileReport { path: &file.path, text: &file.text, report })
    });

    let retired = tree.retired.iter().filter_map(|file| {
        let report = match crate::retired::read_retired(file) {
            Ok(documents) => Report { diagnostics: crate::retired::check_retired(&documents, catalog), syntax: None },
            Err(report) => report,
        };

        (!report.is_empty()).then_some(FileReport { path: &file.path, text: &file.text, report })
    });

    organizations.chain(indexes).chain(problems).chain(lists).chain(retired).collect()
}

/// The registry names a document by its place in the tree, so the `id` and `version` in the file
/// must match the place. A file that is not JSON has no finding here, because the compile reports it.
fn position_findings(definition: &Definition) -> Vec<Diagnostic> {
    let Ok(value) = serde_json::from_str::<Value>(&definition.text) else {
        return Vec::new();
    };

    let position = &definition.position;
    let id = position.id();
    let stated = |key: &str| value.get(key).and_then(Value::as_str);

    let id_finding = stated("id").filter(|stated| *stated != id).map(|stated| {
        Diagnostic::new(
            Code::PathMismatch,
            "/id",
            format!("the id is `{stated}`, but `{}` is the place of `{id}`", position.place()),
        )
        .help(format!("change the id to `{id}`, or move the file to the place of `{stated}`"))
    });

    let named_version = position.version.as_deref();
    let version_finding =
        stated("version").filter(|stated| named_version.is_some_and(|named| named != *stated)).map(|stated| {
            let named = named_version.unwrap_or_default();

            Diagnostic::new(
                Code::PathMismatch,
                "/version",
                format!("the version is `{stated}`, but the file is `{named}.json`"),
            )
            .help(format!("rename the file to `{stated}.json`, or change the version to `{named}`"))
        });

    id_finding.into_iter().chain(version_finding).collect()
}

/// The paths to report on. No paths means the whole root.
struct Scope {
    paths: Vec<PathBuf>,
}

impl Scope {
    fn new(root: &Path, paths: &[PathBuf]) -> Result<Self, CliError> {
        let root = canonical(root)?;
        let paths = paths.iter().map(|path| canonical(path)).collect::<Result<Vec<_>, _>>()?;

        if let Some(outside) = paths.iter().find(|path| !path.starts_with(&root)) {
            return Err(format!("`{}` is not under the root `{}`", outside.display(), root.display()).into());
        }

        Ok(Self { paths })
    }

    fn contains(&self, path: &Path) -> bool {
        self.paths.is_empty()
            || canonical(path).is_ok_and(|path| self.paths.iter().any(|scope| path.starts_with(scope)))
    }
}

fn canonical(path: &Path) -> Result<PathBuf, CliError> {
    Ok(path.canonicalize().map_err(|error| format!("cannot find `{}`: {error}", path.display()))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN_TRANSFER: &str =
        include_str!("../../../../definitions/solana.org/compiled/interfaces/token/transfer.json");
    const SYSTEM_TRANSFER: &str =
        include_str!("../../../../definitions/solana.org/compiled/implementations/system/token/transfer.json");

    /// A baseline that holds every UX finding of `definitions`, so that a test sees only the others.
    fn held(definitions: &[Definition]) -> crate::tree::UxBaselineFile {
        let texts: Vec<&str> = definitions.iter().map(|definition| definition.text.as_str()).collect();
        let entries =
            definitions.iter().zip(intents_compiler::ux_findings(&texts)).filter_map(|(definition, found)| {
                let value: Value = serde_json::from_str(&definition.text).ok()?;
                let key = format!("{}@{}", value.get("id")?.as_str()?, value.get("version")?.as_str()?);
                let codes: Vec<&str> = found.iter().map(|finding| finding.code.as_str()).collect();

                (!codes.is_empty()).then(|| (key, serde_json::json!(codes)))
            });
        let text = Value::Object(entries.collect()).to_string();

        crate::tree::UxBaselineFile { path: PathBuf::from("ux-baseline.json"), text }
    }

    fn tree(definitions: Vec<Definition>) -> Tree {
        Tree {
            ux_baseline: Some(held(&definitions)),
            definitions,
            indexes: Vec::new(),
            organizations: Vec::new(),
            retired: Vec::new(),
            labels: Vec::new(),
            strays: Vec::new(),
            index_problems: Vec::new(),
            snapshots: Vec::new(),
            sources: crate::sources::Sources::default(),
            sourced: Vec::new(),
            source_reports: Vec::new(),
        }
    }

    /// Before `plan` and `apply` took a checked tree, they refused only compile findings, so a
    /// document whose index did not read published with none of its settings.
    #[test]
    fn a_publish_takes_only_a_tree_that_lint_passes() {
        let interface = || vec![Definition::at("solana.org/compiled/interfaces/token/transfer.json", TOKEN_TRANSFER)];
        assert!(check(&tree(interface())).is_ok());

        let mut broken_index = tree(interface());
        broken_index.index_problems.push(crate::indexes::IndexProblem {
            path: PathBuf::from("solana.org/compiled/interfaces/token/transfer.json"),
            text: TOKEN_TRANSFER.to_owned(),
            message: "two versions hold `index`".to_owned(),
        });
        assert!(compile_tree(&broken_index).reports.is_empty());
        assert!(!lint(&broken_index, UxLevel::Baseline).reports.is_empty());
        assert!(check(&broken_index).is_err());

        let mut stray = tree(interface());
        stray.strays.push(PathBuf::from("chewing.glass/interfaces/token.json"));
        assert!(check(&stray).is_err());
    }

    #[test]
    fn the_definitions_in_this_repository_have_no_findings() {
        let tree = Tree::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../definitions")).unwrap();

        assert!(lint(&tree, UxLevel::Baseline).reports.is_empty());
    }

    #[test]
    fn the_id_and_version_match_the_place_of_the_file() {
        let tree = tree(vec![
            Definition::at("solana.org/compiled/interfaces/token/transfer.json", TOKEN_TRANSFER),
            Definition::at("chewing.glass/compiled/implementations/sol/transfer/9.9.9.json", SYSTEM_TRANSFER),
        ]);

        let reports = lint(&tree, UxLevel::Baseline).reports;
        let report = &reports.first().unwrap().report;

        assert_eq!(reports.len(), 1);
        assert_eq!(report.codes(), [Code::PathMismatch, Code::PathMismatch]);
        assert_eq!(
            report.diagnostics.first().unwrap().message,
            "the id is `solana.org/system.token.transfer`, but `chewing.glass/compiled/implementations/sol/transfer/` is the place of \
             `chewing.glass/sol.transfer`"
        );
    }

    #[test]
    fn an_implementation_of_a_failed_interface_says_so() {
        let broken = TOKEN_TRANSFER.replacen("\"type\": \"address\"", "\"type\": \"adress\"", 1);
        let tree = tree(vec![
            Definition::at("solana.org/compiled/interfaces/token/transfer.json", &broken),
            Definition::at("solana.org/compiled/implementations/system/token/transfer.json", SYSTEM_TRANSFER),
        ]);

        let codes: Vec<Vec<Code>> =
            lint(&tree, UxLevel::Baseline).reports.iter().map(|report| report.report.codes()).collect();

        assert_eq!(codes, [vec![Code::InvalidValue], vec![Code::InterfaceFailed]]);
    }
}
