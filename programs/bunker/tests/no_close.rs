//! The open text names no nonce and no expiry (`bunker_open_text`). That is safe only while no
//! instruction closes a bunker account or shrinks it to zero, because a bunker that opens again
//! would accept the owner's old open signature. These tests read the program's source, and fail
//! when it gains an instruction or a call that can close or shrink an account.

use std::fs;
use std::path::{Path, PathBuf};

/// Each instruction of the program. A new one must not close or shrink a bunker account to zero.
/// If it does, the open text needs a nonce first.
const INSTRUCTIONS: [&str; 17] = [
    "propose_owner",
    "cancel_owner_proposal",
    "accept_owner",
    "configure",
    "widen_scope",
    "narrow_scope",
    "add_vault",
    "set_config_authority",
    "initialize_pause",
    "set_paused",
    "set_pause_authority",
    "cancel",
    "open",
    "register_key",
    "execute",
    "write_signature_buffer",
    "close_signature_buffer",
];

/// The calls that change an account's length or move it to another owner.
const ACCOUNT_CHANGES: [&str; 6] = ["close", "realloc", "resize", "assign", "set_lamports", "truncate"];

/// Each call of [`ACCOUNT_CHANGES`] in the program, by file. `widen_scope` and `narrow_scope` set the
/// bunker to the capacity of its entries, which holds the fixed part. `new_bunker` grows the key
/// account for `open` and `accept_owner`, and `register_key` grows it too. `accept_owner` shrinks the
/// old owner's key account by one list entry, never below its fixed part. `accept_owner`, `execute`
/// and `close_signature_buffer` close only a signature buffer, through `signature_source::close`.
/// The buffer's seeds start with `SIGNATURE_BUFFER_SEED`, so a buffer is never a bunker.
const KNOWN_CHANGES: [(&str, &str); 14] = [
    ("instructions/accept_owner.rs", "close"),
    ("instructions/accept_owner.rs", "realloc_account"),
    ("instructions/execute.rs", "close"),
    ("instructions/register_key.rs", "realloc_account"),
    ("instructions/signature_buffer.rs", "close"),
    ("lib.rs", "close_signature_buffer"),
    ("new_bunker.rs", "realloc_account"),
    ("scope_entries.rs", "resize_to_capacity"),
    ("scope_entries.rs", "resize_to_capacity"),
    ("signature_source.rs", "close"),
    ("signature_source.rs", "set_lamports"),
    ("signature_source.rs", "set_lamports"),
    ("signature_source.rs", "close"),
    ("state/pause.rs", "realloc_account"),
];

fn source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn rust_files(directory: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();

    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        match path.is_dir() {
            true => files.extend(rust_files(&path)?),
            false if path.extension().is_some_and(|extension| extension == "rs") => files.push(path),
            false => {}
        }
    }

    files.sort();
    Ok(files)
}

fn code_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|line| !line.starts_with("//"))
}

#[test]
fn the_program_has_only_the_known_instructions() {
    let lib = fs::read_to_string(source().join("lib.rs")).unwrap();
    let (_, program) = lib.split_once("pub mod bunker {").unwrap();
    let names: Vec<&str> = code_lines(program)
        .filter_map(|line| line.strip_prefix("pub fn ")?.split_once('(').map(|(name, _)| name))
        .collect();

    assert_eq!(names, INSTRUCTIONS, "a new instruction must not close a bunker, or the open text needs a nonce");
}

#[test]
fn no_call_closes_or_shrinks_an_account_but_the_known_ones() {
    let root = source();
    let changes: Vec<(String, String)> = rust_files(&root)
        .unwrap()
        .into_iter()
        .flat_map(|path| {
            let file = path.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
            let text = fs::read_to_string(&path).unwrap();

            code_lines(&text)
                .flat_map(|line| line.split(|c: char| !c.is_alphanumeric() && c != '_'))
                .filter(|word| ACCOUNT_CHANGES.iter().any(|change| word.contains(change)))
                .map(|word| (file.clone(), word.to_owned()))
                .collect::<Vec<_>>()
        })
        .collect();
    let known: Vec<(String, String)> =
        KNOWN_CHANGES.iter().map(|(file, call)| ((*file).to_owned(), (*call).to_owned())).collect();

    assert_eq!(changes, known, "a call that closes or shrinks a bunker account needs a nonce in the open text");
}
