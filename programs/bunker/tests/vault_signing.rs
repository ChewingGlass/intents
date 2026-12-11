//! The bunker signs as a vault only with `ApprovedVault::signer_seeds`, and an `ApprovedVault` exists
//! only after the owner's signature verifies (`state/vault.rs`). The types hold that inside the
//! seeds' module. These tests pin what the types cannot: no other file builds vault seeds or a
//! new signing call, and each witness has its one constructor.

use std::fs;
use std::path::{Path, PathBuf};

/// Each file that names a signing call, and the call, once for each time it names it. Only
/// `execution.rs`, `own_call.rs` and `fee.rs` sign as a vault, with `signer_seeds`. The others sign
/// with the seeds of the bunker PDA or of an account that they create.
const SIGNING: [(&str, &str); 24] = [
    ("execution.rs", "PdaSigner"),
    ("execution.rs", "signer_seeds"),
    ("execution.rs", "PdaSigner"),
    ("fee.rs", "invoke_signed_with_slice"),
    ("fee.rs", "signer_seeds"),
    ("fee.rs", "signer_seeds"),
    ("fee.rs", "signer_seeds"),
    ("fee.rs", "invoke_signed_with_slice"),
    ("fee.rs", "invoke_signed_with_slice"),
    ("instructions/add_vault.rs", "invoke_signed_with_slice"),
    ("instructions/add_vault.rs", "PdaSigner"),
    ("instructions/add_vault.rs", "create_account_signed"),
    ("instructions/add_vault.rs", "invoke_signed_with_slice"),
    ("instructions/add_vault.rs", "PdaSigner"),
    ("instructions/register_key.rs", "create_account_signed"),
    ("instructions/signature_buffer.rs", "create_account_signed"),
    ("new_bunker.rs", "invoke_signed_with_slice"),
    ("new_bunker.rs", "PdaSigner"),
    ("new_bunker.rs", "create_account_signed"),
    ("new_bunker.rs", "invoke_signed_with_slice"),
    ("new_bunker.rs", "PdaSigner"),
    ("own_call.rs", "signer_seeds"),
    ("own_call.rs", "new_with_signer"),
    ("state/vault.rs", "signer_seeds"),
];

const SIGNING_WORDS: [&str; 6] = [
    "signer_seeds",
    "PdaSigner",
    "invoke_signed",
    "invoke_signed_with_slice",
    "new_with_signer",
    "create_account_signed",
];

/// The lines outside an `#[account(...)]` constraint that build vault seeds. Only the one in
/// `state/vault.rs` holds the bump, so only it can sign. `admin.rs` derives the vault's address.
const VAULT_SEED_ARRAYS: [(&str, &str); 2] = [
    ("admin.rs", "let seeds = [VAULT_SEED, bunker.as_ref(), core::slice::from_ref(&vault_index)];"),
    ("state/vault.rs", "[VAULT_SEED, self.vault.bunker.as_ref(), &self.vault.index, &self.vault.bump]"),
];

/// Each witness and the one file that may construct it.
const WITNESSES: [(&str, &str); 6] = [
    ("OwnerApproved(())", "owner_signature.rs"),
    ("AdminApproved(())", "admin.rs"),
    ("ProvenOwner { address", "rotation.rs"),
    ("StoredProposal { owner", "rotation.rs"),
    ("ProposalCommitment(", "rotation.rs"),
    ("ApprovedVault {", "state/vault.rs"),
];

fn source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// A Rust file of the program, by its path from `src`, with its code lines.
struct SourceFile {
    file: String,
    lines: Vec<String>,
}

/// Each Rust file of the program but its Kani harnesses.
fn files() -> std::io::Result<Vec<SourceFile>> {
    let root = source();
    let mut paths = Vec::new();
    collect(&root, &mut paths)?;
    paths.sort();

    paths
        .into_iter()
        .filter(|path| path.file_name().is_some_and(|name| name != "proofs.rs"))
        .map(|path| {
            let relative = path.strip_prefix(&root).map_err(std::io::Error::other)?;
            let text = fs::read_to_string(&path)?;
            let lines = text.lines().map(str::trim).filter(|line| !line.starts_with("//")).map(str::to_owned).collect();

            Ok(SourceFile { file: relative.to_string_lossy().into_owned(), lines })
        })
        .collect()
}

fn collect(directory: &Path, paths: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        match path.is_dir() {
            true => collect(&path, paths)?,
            false if path.extension().is_some_and(|extension| extension == "rs") => paths.push(path),
            false => {}
        }
    }

    Ok(())
}

#[test]
fn only_the_known_calls_sign() -> std::io::Result<()> {
    let words = |source: &SourceFile| {
        source
            .lines
            .iter()
            .flat_map(|line| line.split(|c: char| !c.is_alphanumeric() && c != '_'))
            .filter(|word| SIGNING_WORDS.contains(word))
            .map(|word| (source.file.clone(), word.to_owned()))
            .collect::<Vec<_>>()
    };
    let mut found: Vec<(String, String)> = files()?.iter().flat_map(words).collect();
    let mut known: Vec<(String, String)> =
        SIGNING.iter().map(|(file, word)| ((*file).to_owned(), (*word).to_owned())).collect();
    found.sort();
    known.sort();

    assert_eq!(found, known, "a new signing call needs a review of what it signs with");

    Ok(())
}

#[test]
fn only_the_approved_vault_builds_signing_seeds() -> std::io::Result<()> {
    let arrays = |source: &SourceFile| {
        source
            .lines
            .iter()
            .filter(|line| line.contains("[VAULT_SEED") && !line.starts_with("#[account("))
            .map(|line| (source.file.clone(), line.clone()))
            .collect::<Vec<_>>()
    };
    let found: Vec<(String, String)> = files()?.iter().flat_map(arrays).collect();
    let known: Vec<(String, String)> =
        VAULT_SEED_ARRAYS.iter().map(|(file, line)| ((*file).to_owned(), (*line).to_owned())).collect();

    assert_eq!(found, known);

    Ok(())
}

#[test]
fn each_witness_has_one_constructor_file() -> std::io::Result<()> {
    let files = files()?;

    for (constructor, owner) in WITNESSES {
        let constructing: Vec<&str> = files
            .iter()
            .filter(|source| source.lines.iter().any(|line| line.contains(constructor)))
            .map(|source| source.file.as_str())
            .collect();

        assert_eq!(constructing, [owner], "{constructor}");
    }

    Ok(())
}
