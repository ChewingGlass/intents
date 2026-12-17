//! `intents compile`: resolves every program file and interface group file, computes the version of
//! each document that changed, and writes the snapshots and `versions.lock.json` of each
//! organization. `--check` writes nothing and fails when a snapshot or a lock is not current.

use std::path::{Path, PathBuf};

use serde_json::Value;

use intents_compiler::{stubs, Catalog};

use crate::lint::{compile_tree, FileReport, Outcome};
use crate::output::{self, Format};
use crate::publishing::landing::{landing, Change};
use crate::snapshots::{lock_of, next_versions, resolved, stale_reports};
use crate::sources::{lock_text, read_lock, LOCK_FILE};
use crate::tree::Tree;

#[derive(clap::Args)]
pub struct CompileArgs {
    /// The folder that holds `<organization>/programs/` and `<organization>/interfaces/`.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,

    /// Compares the snapshots and the locks with the sources, and writes nothing.
    #[arg(long)]
    check: bool,
}

#[derive(clap::Args)]
pub struct LandingArgs {
    /// The folder that holds the definitions of the release.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,

    /// The `versions.lock.json` of the deployed release, which holds the heads that the registry
    /// serves.
    #[arg(long)]
    from: PathBuf,
}

/// Prints the staged landing of the documents that changed since the deployed release (design 4.4).
pub fn print_landing(args: &LandingArgs) -> Result<Outcome, String> {
    let tree = Tree::read(&args.root)?;
    let catalog = compile_tree(&tree).catalog;
    let deployed = read_lock(&std::fs::read_to_string(&args.from).map_err(|error| error.to_string())?);
    let current = lock_of(&tree, &catalog);

    let changes: Vec<Change> = resolved(&tree)
        .iter()
        .filter_map(|document| {
            let organization = document.id.split('/').next()?;
            let head = current.get(organization)?.get(&document.id)?;
            let old = deployed.get(&document.id);
            let interface = serde_json::from_str::<Value>(&document.definition.text)
                .ok()
                .and_then(|value| Some(value.get("implements")?.as_str()?.split('@').next()?.to_owned()));

            (old.map(|old| &old.sha256) != Some(&head.sha256)).then(|| Change {
                id: document.id.clone(),
                head: old.map(|old| old.version.clone()),
                next: head.version.clone(),
                interface,
            })
        })
        .collect();

    println!("{}", serde_json::to_string_pretty(&landing(&changes)).unwrap_or_default());
    Ok(Outcome::Clean)
}

pub fn run(args: &CompileArgs) -> Result<Outcome, String> {
    let tree = Tree::read(&args.root)?;
    let compiled = compile_tree(&tree);
    let sources = tree.source_reports.iter().map(|source| FileReport {
        path: &source.path,
        text: &source.text,
        report: source.report.clone(),
    });
    let errors: Vec<FileReport<'_>> = compiled.reports.into_iter().chain(sources).collect();

    if !errors.is_empty() {
        print!("{}", output::render(Format::Human, &errors, &[]));
        return Ok(Outcome::Findings);
    }

    missing_entries(&tree).iter().for_each(|warning| eprintln!("warning: {warning}"));
    let changes = next_versions(&tree, &compiled.catalog)?;

    if args.check {
        let stale = stale_reports(&tree, &compiled.catalog);
        print!("{}", output::render(Format::Human, &stale, &[]));
        changes
            .iter()
            .for_each(|change| eprintln!("`{}` takes version {}; run `intents compile`", change.id, change.version));

        return Ok(if stale.is_empty() && changes.is_empty() { Outcome::Clean } else { Outcome::Findings });
    }

    if !changes.is_empty() {
        let mut locks = tree.sources.locks.clone();
        for change in &changes {
            let organization = change.id.split('/').next().unwrap_or_default();
            if let Some(head) = locks.get_mut(organization).and_then(|lock| lock.get_mut(&change.id)) {
                head.version = change.version.clone();
            }
        }

        // The bumped versions resolve into the documents only when the tree is read again.
        write_locks(&args.root, &locks)?;
        let tree = Tree::read(&args.root)?;
        return write_tree(&args.root, &tree, &compile_tree(&tree).catalog);
    }

    write_tree(&args.root, &tree, &compiled.catalog)
}

fn write_tree(root: &Path, tree: &Tree, catalog: &Catalog) -> Result<Outcome, String> {
    write_snapshots(tree)?;
    write_locks(root, &lock_of(tree, catalog))?;
    eprintln!("compiled {} documents", resolved(tree).len());

    Ok(Outcome::Clean)
}

fn write_snapshots(tree: &Tree) -> Result<(), String> {
    let documents = resolved(tree);
    let orphans = tree
        .snapshots
        .iter()
        .filter(|snapshot| !documents.iter().any(|document| document.definition.path == snapshot.path));

    for snapshot in orphans {
        std::fs::remove_file(&snapshot.path)
            .map_err(|error| format!("cannot remove `{}`: {error}", snapshot.path.display()))?;
    }

    let current = |document: &&crate::snapshots::Resolved<'_>| {
        tree.snapshots
            .iter()
            .any(|snapshot| snapshot.path == document.definition.path && snapshot.text == document.definition.text)
    };

    documents.iter().filter(|document| !current(document)).try_for_each(|document| {
        let path = &document.definition.path;
        path.parent().map(std::fs::create_dir_all).transpose().map_err(|error| error.to_string())?;
        std::fs::write(path, &document.definition.text)
            .map_err(|error| format!("cannot write `{}`: {error}", path.display()))
    })
}

fn write_locks(root: &Path, locks: &std::collections::BTreeMap<String, crate::sources::Lock>) -> Result<(), String> {
    locks.iter().try_for_each(|(organization, lock)| {
        let path = root.join(organization).join(LOCK_FILE);
        std::fs::write(&path, lock_text(lock)).map_err(|error| format!("cannot write `{}`: {error}", path.display()))
    })
}

/// A warning for each IDL instruction that its program file has no entry for.
fn missing_entries(tree: &Tree) -> Vec<String> {
    tree.sources
        .programs
        .iter()
        .flat_map(|path| {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            let value: Value = serde_json::from_str(&text).unwrap_or_default();
            let base = path.parent().unwrap_or(Path::new("."));
            let idl = value
                .pointer("/idl/path")
                .and_then(Value::as_str)
                .and_then(|idl| std::fs::read_to_string(base.join(idl)).ok());
            let instructions = value.get("instructions").cloned().unwrap_or_default();
            let directory = instructions.get("include").and_then(Value::as_str).map(|folder| base.join(folder));
            let has_entry = |name: &str| {
                instructions.get(name).is_some()
                    || directory.as_ref().is_some_and(|folder| folder.join(format!("{name}.json")).exists())
            };
            let names = idl.and_then(|idl| stubs(&idl).ok()).map(|generated| generated.stubs).unwrap_or_default();

            names
                .into_iter()
                .filter(|stub| !has_entry(&stub.instruction))
                .map(|stub| {
                    format!("{}: `{}` has no entry; run `intents init` to add a stub", path.display(), stub.instruction)
                })
                .collect::<Vec<_>>()
        })
        .collect()
}
