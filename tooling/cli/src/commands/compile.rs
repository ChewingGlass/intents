//! `intents compile`: resolves every program file and interface group file, computes the version of
//! each document that changed, and writes the snapshots and `versions.lock.json` of each
//! organization. `--check` writes nothing and fails when a snapshot or a lock is not current.

use std::path::{Path, PathBuf};

use serde_json::Value;

use intents_compiler::stubs;

use crate::lint::{compile_tree, FileReport, Outcome};
use crate::output::{self, Format};
use crate::snapshots::{lock_of, next_versions, resolved, stale_reports};
use crate::sources::{lock_text, LOCK_FILE};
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

        write_locks(&args.root, &locks)?;
        return run(args);
    }

    write_snapshots(&tree)?;
    write_locks(&args.root, &lock_of(&tree, &compiled.catalog))?;
    eprintln!("compiled {} documents", resolved(&tree).len());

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
