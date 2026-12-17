//! The signing accounts sit between the accounts of earlier rounds and the last account, so a
//! builder that reads the remaining accounts by position reads the wrong accounts. This test fails
//! when a builder in this repository does. A builder reads earlier accounts with
//! `Build::earlier_accounts`, and finds any other remaining account by its address.

use std::fs;
use std::path::{Path, PathBuf};

const BY_POSITION: [&str; 7] = [
    "remaining.split_last",
    "remaining.last(",
    "remaining.split_at",
    "remaining.split_first",
    "remaining.first(",
    "remaining.get(",
    "remaining[",
];

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).map(|entries| entries.flatten().map(|entry| entry.path()).collect::<Vec<_>>());

    entries
        .unwrap_or_default()
        .into_iter()
        .flat_map(|path| match path.is_dir() {
            true => rust_files(&path),
            false => path.extension().is_some_and(|extension| extension == "rs").then_some(path).into_iter().collect(),
        })
        .collect()
}

#[test]
fn no_builder_reads_the_remaining_accounts_by_position() {
    let builders = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../programs/builders");
    let sources: Vec<PathBuf> = fs::read_dir(&builders)
        .map(|entries| entries.flatten().map(|entry| entry.path().join("src")).collect())
        .unwrap_or_default();
    let files: Vec<PathBuf> = sources.iter().flat_map(|source| rust_files(source)).collect();
    let builds = |text: &str| text.contains("Build::new");
    let offenders: Vec<String> = files
        .iter()
        .filter_map(|path| Some((path, fs::read_to_string(path).ok()?)))
        .filter(|(_, text)| builds(text))
        .flat_map(|(path, text)| {
            BY_POSITION
                .iter()
                .filter(|pattern| text.contains(*pattern))
                .map(|pattern| format!("{}: {pattern}", path.display()))
                .collect::<Vec<_>>()
        })
        .collect();

    assert!(!files.is_empty(), "no builder source under {}", builders.display());
    assert!(offenders.is_empty(), "read earlier accounts with `Build::earlier_accounts`: {offenders:?}");
}
