//! Account checks belong in the accounts struct. Clippy bans what it can in `programs/clippy.toml`. It
//! also sees the code that Anchor's macros write, so these tests cover the methods that Anchor calls.

#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const PROGRAMS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../programs");
const BUILDER_LIBRARY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../core/builder");
const ACCOUNT_TYPES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../core/accounts");
const BANNED_CALLS: [&str; 3] = [".is_signer()", ".owned_by(", ".lamports()"];
/// A comment with this marker and a reason, on the line above a call, permits the call.
const PERMIT: &str = "// allow-account-check: ";

fn files_under(directory: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| !["target", "tests", "node_modules"].iter().any(|skipped| path.ends_with(skipped)))
        .flat_map(|path| if path.is_dir() { files_under(&path) } else { vec![path] })
        .collect()
}

fn is_permit(line: &str) -> bool {
    line.trim_start().strip_prefix(PERMIT).is_some_and(|reason| !reason.trim().is_empty())
}

fn banned_calls(source: &str) -> Vec<usize> {
    let line_above = std::iter::once("").chain(source.lines());

    (1..)
        .zip(source.lines().zip(line_above))
        .filter(|(_, (line, above))| BANNED_CALLS.iter().any(|call| line.contains(call)) && !is_permit(above))
        .map(|(line_number, _)| line_number)
        .collect()
}

#[test]
fn a_call_needs_a_permit_with_a_reason() {
    assert_eq!(banned_calls("view.is_signer()"), [1]);
    assert_eq!(banned_calls("// allow-account-check: \nview.owned_by(&ID)"), [2]);
    assert!(banned_calls("// allow-account-check: a remaining account\nview.owned_by(&ID)").is_empty());
}

#[test]
fn programs_check_accounts_in_the_accounts_struct() {
    let found: Vec<String> = [PROGRAMS, BUILDER_LIBRARY, ACCOUNT_TYPES]
        .iter()
        .flat_map(|root| files_under(Path::new(root)))
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .flat_map(|path| {
            let source = std::fs::read_to_string(&path).unwrap();

            banned_calls(&source).into_iter().map(|line| format!("{}:{line}", path.display())).collect::<Vec<_>>()
        })
        .collect();

    assert!(found.is_empty(), "see \"Account checks\" in AGENTS.md:\n{}", found.join("\n"));
}

/// Clippy reads only the nearest configuration, so a second file turns off the bans for its crate.
#[test]
fn one_clippy_configuration_covers_every_program() {
    let configurations: Vec<PathBuf> =
        files_under(Path::new(PROGRAMS)).into_iter().filter(|path| path.ends_with("clippy.toml")).collect();

    assert_eq!(configurations, [Path::new(PROGRAMS).join("clippy.toml")]);
}

fn field<'v>(value: &'v Value, name: &str) -> &'v Value {
    value.get(name).unwrap()
}

/// The folders of the path crates outside `programs` that a program builds: each dependency that is
/// not a dev, optional or offchain dependency, from each program, in turn.
fn shared_program_crates() -> Vec<PathBuf> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--locked"])
        .current_dir(PROGRAMS)
        .output()
        .unwrap();
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let packages = field(&metadata, "packages").as_array().unwrap();
    let folder = |package: &Value| {
        Path::new(field(package, "manifest_path").as_str().unwrap()).parent().unwrap().canonicalize().unwrap()
    };
    let is_program = |package: &&Value| {
        let targets = field(package, "targets").as_array().unwrap();
        targets
            .iter()
            .any(|target| field(target, "crate_types").as_array().unwrap().iter().any(|kind| kind == "cdylib"))
    };
    let onchain_paths = |package: &Value| -> Vec<PathBuf> {
        let dependencies = field(package, "dependencies").as_array().unwrap().iter();
        let onchain = dependencies.filter(|dependency| {
            let kind = field(dependency, "kind").as_str().unwrap_or("normal");
            let offchain = field(dependency, "target").as_str().is_some_and(|target| target.contains("not(target_os"));
            kind != "dev" && field(dependency, "optional") == false && !offchain
        });

        onchain.filter_map(|dependency| Path::new(dependency.get("path")?.as_str()?).canonicalize().ok()).collect()
    };

    let mut found: Vec<PathBuf> = Vec::new();
    let mut waiting: Vec<PathBuf> = packages.iter().filter(is_program).map(folder).collect();

    while let Some(next) = waiting.pop() {
        let package = packages.iter().find(|package| folder(package) == next).unwrap();
        let unseen: Vec<PathBuf> = onchain_paths(package).into_iter().filter(|path| !found.contains(path)).collect();
        found.extend(unseen.iter().cloned());
        waiting.extend(unseen);
    }

    let programs = Path::new(PROGRAMS).canonicalize().unwrap();
    found.retain(|path| !path.starts_with(&programs));
    found.sort();
    found
}

/// Clippy reads the `clippy.toml` in a crate's folder before the one of the workspace that it lints.
/// The root workspace lints the shared crates that programs build, so each one links the program
/// configuration.
#[test]
fn every_shared_program_crate_links_the_program_configuration() {
    let configuration = Path::new(PROGRAMS).join("clippy.toml").canonicalize().unwrap();
    let crates = shared_program_crates();
    let unlinked: Vec<String> = crates
        .iter()
        .filter(|folder| folder.join("clippy.toml").canonicalize().ok() != Some(configuration.clone()))
        .map(|folder| folder.display().to_string())
        .collect();

    assert!(crates.iter().any(|folder| folder.ends_with("crates/core/accounts")));
    assert!(unlinked.is_empty(), "link `clippy.toml` to `programs/clippy.toml` in:\n{}", unlinked.join("\n"));
}
