//! Every program folder of the definitions reads the IDLs that exist for its programs, every vendored
//! IDL has a program file that reads it, and no program file states a fact as bytes that one of its
//! IDLs names: a static or program recipe, a PDA, an account discriminator, an authority offset or a
//! field offset. Each exception has a reason.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::idl::{AccountDefault, Idl, SeedValue};
use super::layout::AccountLayout;
use super::tests::ROOT;
use super::{idl_texts, ProgramText};

/// Program folders whose program file reads no IDL.
const NO_IDL: [(&str, &str); 4] = [
    (
        "chewing.glass/programs/hastra",
        "The Hastra IDLs are only release assets of v0.0.5, and the programs run other commits. The refresh reads no release asset.",
    ),
    ("chewing.glass/programs/ondo", "Ondo actions are remote recipes. No Ondo program is called."),
    ("chewing.glass/programs/privacyRings", "Shielded recipes name only the pool program, and no account of it."),
    ("chewing.glass/programs/testProvider", "A remote recipe of a test provider."),
];

/// Explicit static or program recipes in a program file that reads an IDL.
const EXPLICIT: [(&str, &str); 6] = [
    (
        "chewing.glass/jupiter.lend.vault.deposit",
        "A composition orders the account table by first use, so the ATA create would move every account.",
    ),
    (
        "chewing.glass/jupiter.lend.vault.withdraw",
        "A composition orders the account table by first use, so the ATA create would move every account.",
    ),
    ("ore.com/ore.miner.claim.ore", "The ORE IDL names 6 checkpoint accounts, and the program takes 8."),
    ("ore.com/ore.miner.claim.sol", "The ORE IDL names 6 checkpoint accounts, and the program takes 8."),
    (
        "solana.org/squads.v4.closeReview",
        "The account table holds the multisig, which no instruction names. A short entry drops it.",
    ),
    (
        "solana.org/intents.bunker.open",
        "The data writes the address of the own scope, which `add_labels` does not take as an account.",
    ),
];

/// Program folders whose IDL layouts do not hold the bytes that the accounts hold.
const LAYOUT_DIFFERS: [(&str, &str); 1] = [(
    "ore.com/programs/ore",
    "The Codama trees of ORE leave out the 8-byte Steel discriminator, so each field offset is 8 bytes early.",
)];

fn listed(folder: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> =
        std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    entries.sort();
    entries
}

/// The folders below `<organization>/<below>` of every organization.
fn organization_folders(below: &str) -> Vec<PathBuf> {
    listed(&Path::new(ROOT).join("definitions"))
        .iter()
        .map(|organization| organization.join(below))
        .filter(|folder| folder.is_dir())
        .flat_map(|folder| listed(&folder))
        .collect()
}

fn program_folders() -> Vec<PathBuf> {
    organization_folders("programs")
}

fn folder_name(folder: &Path) -> String {
    let parts: Vec<String> =
        folder.components().rev().take(3).map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();

    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// The IDLs of a program file.
fn file_idls(path: &Path, text: &str) -> Vec<Idl> {
    let texts = idl_texts(ProgramText { text, path: Some(path) }).unwrap();

    texts.values().map(|text| Idl::parse(text).unwrap()).collect()
}

#[test]
fn every_program_folder_reads_an_idl_or_states_why_not() {
    let missing: Vec<String> = program_folders()
        .iter()
        .filter(|folder| {
            let text = std::fs::read_to_string(folder.join("program.json")).unwrap();
            let reads_an_idl = serde_json::from_str::<Value>(&text).unwrap().get("idls").is_some();

            !reads_an_idl && !NO_IDL.iter().any(|(name, _)| *name == folder_name(folder))
        })
        .map(|folder| folder_name(folder))
        .collect();

    assert!(missing.is_empty(), "program folders without an IDL or a reason: {missing:?}");
}

#[test]
fn every_vendored_idl_is_read_by_a_program_file() {
    let read: BTreeSet<PathBuf> = program_folders()
        .iter()
        .flat_map(|folder| {
            let value: Value =
                serde_json::from_str(&std::fs::read_to_string(folder.join("program.json")).unwrap()).unwrap();
            let paths: Vec<PathBuf> = value
                .get("idls")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(_, idl)| folder.join(idl.get("path")?.as_str()?).canonicalize().ok())
                .collect();
            paths
        })
        .collect();
    let unread: Vec<String> = ["idls/fetched", "idls/built"]
        .iter()
        .flat_map(|kind| organization_folders(kind))
        .filter(|folder| !listed(folder).iter().any(|file| file.canonicalize().is_ok_and(|file| read.contains(&file))))
        .map(|folder| folder_name(&folder))
        .collect();

    assert!(unread.is_empty(), "vendored IDLs that no program file reads: {unread:?}");
}

#[test]
fn no_program_file_writes_a_recipe_that_its_idl_can_state() {
    let explicit: Vec<String> = program_folders()
        .iter()
        .filter_map(|folder| std::fs::read_to_string(folder.join("program.json")).ok())
        .flat_map(|text| {
            let value: Value = serde_json::from_str(&text).unwrap();
            let reads_an_idl = value.get("idls").is_some();
            let organization = value["organization"].as_str().unwrap_or_default().to_owned();
            let program_name = value["programName"].as_str().unwrap_or_default().to_owned();
            let entries = value
                .get("implementations")
                .and_then(Value::as_object)
                .cloned()
                .into_iter()
                .flatten()
                .filter(|(_, entry)| {
                    matches!(entry.pointer("/recipe/kind").and_then(Value::as_str), Some("static" | "program"))
                })
                .map(|(key, _)| format!("{organization}/{program_name}.{key}"))
                .collect::<Vec<_>>();

            entries.into_iter().filter(move |_| reads_an_idl)
        })
        .filter(|id| !EXPLICIT.iter().any(|(name, _)| name == id))
        .collect();

    assert!(explicit.is_empty(), "explicit recipes in program files with an IDL: {explicit:?}");
}

#[test]
fn no_program_file_writes_bytes_that_its_idls_name() {
    let findings: Vec<String> = program_folders()
        .iter()
        .filter_map(|folder| {
            let path = folder.join("program.json");
            let text = std::fs::read_to_string(&path).ok()?;
            Some((folder_name(folder), path, text))
        })
        .flat_map(|(name, path, text)| {
            let value: Value = serde_json::from_str(&text).unwrap();
            let idls = file_idls(&path, &text);
            let layouts = !LAYOUT_DIFFERS.iter().any(|(folder, _)| *folder == name);
            let mut found = Vec::new();
            Scan { idls: &idls, layouts, found: &mut found }.value(&value, "", None, None);

            found.into_iter().map(move |finding| format!("{name}{finding}"))
        })
        .collect();

    assert!(findings.is_empty(), "bytes that an IDL of the program file names:\n{}", findings.join("\n"));
}

/// A walk of a program file that records each fact that one of its IDLs names.
struct Scan<'s> {
    idls: &'s [Idl],
    /// Whether the IDL layouts hold the offsets of the accounts.
    layouts: bool,
    found: &'s mut Vec<String>,
}

impl Scan<'_> {
    fn value(&mut self, value: &Value, pointer: &str, key: Option<&str>, parent: Option<&str>) {
        match value {
            Value::Object(object) => {
                self.object(value, pointer, key, parent);
                object
                    .iter()
                    .for_each(|(inner, child)| self.value(child, &format!("{pointer}/{inner}"), Some(inner), key));
            }
            Value::Array(list) => {
                list.iter()
                    .enumerate()
                    .for_each(|(at, child)| self.value(child, &format!("{pointer}/{at}"), None, key));
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }

    fn object(&mut self, value: &Value, pointer: &str, key: Option<&str>, parent: Option<&str>) {
        let text = |name: &str| value.get(name).and_then(Value::as_str);
        let owner_idl = text("owner").and_then(|owner| self.idls.iter().find(|idl| idl.program == owner));

        if let (Some(idl), Some(discriminator)) = (owner_idl, text("discriminator")) {
            if account_of_discriminator(idl, discriminator).is_some() {
                self.found.push(format!("{pointer}: discriminator {discriminator} is an account type"));
            }
        }

        if let (Some(idl), true) = (owner_idl, self.layouts) {
            let kind = text("accountType")
                .map(str::to_owned)
                .or_else(|| text("discriminator").and_then(|hex| account_of_discriminator(idl, hex)));
            let offsets = value.get("authorities").and_then(Value::as_array).into_iter().flatten();
            let authority_offsets: Vec<usize> =
                offsets.filter_map(|authority| authority.get("offset")?.as_str()?.parse().ok()).collect();

            for offset in authority_offsets {
                if field_at(idl, kind.as_deref(), offset, 32).is_some() {
                    self.found.push(format!("{pointer}: authority offset {offset} is a field"));
                }
            }

            let read_offset = value.get("account").and(text("offset")).and_then(|offset| offset.parse::<usize>().ok());
            let size = match (text("length"), key, parent) {
                (Some(length), _, _) => length.parse().ok(),
                (None, Some("read"), Some("address")) | (None, Some("address"), _) => Some(32),
                (None, Some("u64" | "i64"), _) => Some(8),
                (None, Some("u128"), _) => Some(16),
                (None, _, _) => None,
            };

            if let (Some(offset), Some(size)) = (read_offset, size) {
                if field_at(idl, None, offset, size).is_some() {
                    self.found.push(format!("{pointer}: offset {offset} is a field"));
                }
            }
        }

        if let Some(pda) = value.get("pda").filter(|pda| pda.get("seeds").is_some_and(Value::is_array)) {
            if self.idls.iter().any(|idl| idl_has_pda(idl, pda)) {
                self.found.push(format!("{pointer}/pda: an IDL declares this PDA"));
            }
        }
    }
}

fn account_of_discriminator(idl: &Idl, hex: &str) -> Option<String> {
    let named = idl.accounts.iter().filter(|layout: &&AccountLayout| {
        layout.discriminator.as_deref().is_some_and(|bytes| crate::encoding::to_hex(bytes) == hex)
    });
    let names: Vec<&str> = named.map(|layout| layout.name.as_str()).collect();

    match names.as_slice() {
        [one] => Some((*one).to_owned()),
        _ => None,
    }
}

/// The one field of `size` bytes at `offset`, in the named account or in any account.
fn field_at(idl: &Idl, account: Option<&str>, offset: usize, size: usize) -> Option<String> {
    let matches: Vec<&str> = idl
        .accounts
        .iter()
        .filter(|layout| account.is_none_or(|name| layout.name == name))
        .filter(|layout| layout.fields.iter().any(|field| field.offset == offset && field.size == size))
        .map(|layout| layout.name.as_str())
        .collect();

    match matches.as_slice() {
        [one] => Some((*one).to_owned()),
        _ => None,
    }
}

/// Whether an IDL derives a PDA of this shape: the same program, constants at the same places, and
/// a variable at each other place.
fn idl_has_pda(idl: &Idl, pda: &Value) -> bool {
    let hand: Vec<Option<Vec<u8>>> = pda["seeds"].as_array().into_iter().flatten().map(constant_bytes).collect();
    let program = pda.get("program").and_then(Value::as_str);
    let defaults = idl
        .instructions
        .iter()
        .flat_map(|instruction| instruction.accounts.iter().filter_map(|account| account.default.as_ref()))
        .chain(idl.pdas.iter().map(|(_, default)| default));

    defaults.into_iter().any(|default| {
        let AccountDefault::Pda { program: seed_program, seeds } = default else { return false };
        let derived = match seed_program {
            None => Some(idl.program.clone()),
            Some(SeedValue::Bytes(bytes)) => Some(bs58::encode(bytes).into_string()),
            Some(SeedValue::Account(_) | SeedValue::Data { .. } | SeedValue::Unsupported(_)) => None,
        };
        let same_seeds = seeds.len() == hand.len()
            && seeds.iter().zip(&hand).all(|(seed, hand)| match (seed, hand) {
                (SeedValue::Bytes(bytes), Some(constant)) => bytes == constant,
                (SeedValue::Account(_) | SeedValue::Data { .. }, None) => true,
                _ => false,
            });

        derived.is_some() && derived.as_deref() == program && same_seeds
    })
}

/// The bytes of a constant seed, or `None` for a seed that holds a value of the plan.
fn constant_bytes(seed: &Value) -> Option<Vec<u8>> {
    let text = seed.get("value")?.as_str().filter(|text| !text.contains('{'))?;

    match seed.get("encoding")?.as_str()? {
        "utf8" => Some(text.as_bytes().to_vec()),
        "hex" => crate::encoding::hex(text).ok(),
        "address" => bs58::decode(text).into_vec().ok(),
        _ => None,
    }
}
