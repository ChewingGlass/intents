//! Both workspaces turn overflow checks off for every package that is not a member, with
//! `[profile.release.package."*"]`. That pattern also matches a path crate of this repository that
//! is not a member, so each such crate must turn the checks on again by name.

use std::error::Error;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

const OWN_CRATE_CHECKS: &str = "overflow-checks = true";

/// The local packages that a workspace builds but does not hold as members.
fn path_crates_outside_members(workspace: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output =
        Command::new(cargo).args(["metadata", "--format-version", "1", "--locked"]).current_dir(workspace).output()?;
    let metadata: Value = serde_json::from_slice(&output.stdout)?;
    let members = metadata.get("workspace_members").and_then(Value::as_array).ok_or("no workspace members")?;
    let packages = metadata.get("packages").and_then(Value::as_array).ok_or("no packages")?;

    Ok(packages
        .iter()
        .filter(|package| package.get("source").is_some_and(Value::is_null))
        .filter(|package| package.get("id").is_some_and(|id| !members.contains(id)))
        .filter_map(|package| package.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect())
}

fn crates_without_checks(workspace: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let manifest = std::fs::read_to_string(workspace.join("Cargo.toml"))?;

    Ok(path_crates_outside_members(workspace)?
        .into_iter()
        .filter(|name| !manifest.contains(&format!("[profile.release.package.{name}]\n{OWN_CRATE_CHECKS}\n")))
        .collect())
}

#[test]
fn every_path_crate_keeps_overflow_checks() -> Result<(), Box<dyn Error>> {
    let intents = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");

    for workspace in [intents.clone(), intents.join("programs")] {
        let missing = crates_without_checks(&workspace)?;
        assert_eq!(missing, Vec::<String>::new(), "{} turns overflow checks off for these crates", workspace.display());
    }

    Ok(())
}
