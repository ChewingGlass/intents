//! `intents drift`: reads each program's current onchain IDL, lowers the program file against it,
//! and names each document that would change. It only warns, because keeping a program file
//! current is the author's job.
//!
//! The onchain IDL is the Program Metadata `idl` account of the program, or else its Anchor IDL
//! account. An IDL with the SHA-256 of the vendored copy is current. A legacy Anchor or Shank IDL
//! does not lower without a conversion, so drift names it as changed and stops there.
//!
//! Drift reads only the origin that `source.json` names. An IDL vendored from a published file has
//! no onchain origin: an onchain IDL account of that program can be older than the program, as
//! Pump's Anchor IDL account is. `scripts/refresh-idls.mjs` follows the branch of such a file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use clap::Args;
use serde_json::Value;
use sha2::{Digest, Sha256};

use intents_client::json::from_base58;
use intents_client::Client;
use intents_compiler::{idl_texts, resolve_program, Catalog, ProgramText};
use intents_registry_client::find_program_address;
use intents_spec::Address;

use crate::args::rpc_url;
use crate::lint::{compile_tree, Outcome};
use crate::tree::Tree;

const PROGRAM_METADATA: &str = "ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S";

#[derive(Args)]
pub struct DriftArgs {
    /// The folder that holds `<organization>/programs/`.
    #[arg(long, default_value = "definitions")]
    root: PathBuf,
    #[arg(long, env = "RPC_URL", hide_env_values = true, value_parser = rpc_url)]
    rpc: String,
}

/// What the onchain IDL of one program means for its program file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Drift {
    NoOnchainIdl,
    Current,
    /// The onchain IDL differs from the vendored copy, and it does not parse as an Anchor IDL or a
    /// Codama tree.
    Unreadable(String),
    /// The program file does not resolve against the onchain IDL.
    Unresolved(String),
    /// The documents whose resolution differs from their snapshots.
    Changed(Vec<String>),
}

pub fn run(args: &DriftArgs) -> Result<Outcome, String> {
    let tree = Tree::read(&args.root)?;
    let catalog = compile_tree(&tree).catalog;
    let snapshots = snapshot_values(&tree);
    let client = Client::new(&args.rpc);

    for path in program_files(&args.root)? {
        let text = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let Some(file) = ProgramFile::read(&path, &text) else { continue };

        if let IdlOrigin::Published(url) = &file.origin {
            println!("{}: vendored from {url}; the IDL refresh follows its branch", path.display());
            continue;
        }

        let addresses = [metadata_address(&file.program)?, anchor_idl_address(&file.program)?];
        let accounts = client.accounts(&addresses).map_err(|error| error.to_string())?;
        let [metadata, anchor] = [0, 1].map(|at| accounts.get(at).cloned().flatten().map(|account| account.data));
        let onchain = onchain_idl(metadata.as_deref(), anchor.as_deref())?;
        let drift = match onchain {
            Some(bytes) => file.drift(&bytes, &catalog, &snapshots),
            None => Drift::NoOnchainIdl,
        };

        println!("{}: {}", path.display(), describe(&drift));
    }

    Ok(Outcome::Clean)
}

fn describe(drift: &Drift) -> String {
    match drift {
        Drift::NoOnchainIdl => "no onchain IDL".into(),
        Drift::Current => "current".into(),
        Drift::Unreadable(reason) => format!("warning: the onchain IDL changed, and it does not lower: {reason}"),
        Drift::Unresolved(reason) => {
            format!("warning: the program file does not resolve against the onchain IDL: {reason}")
        }
        Drift::Changed(documents) if documents.is_empty() => "the onchain IDL changed, and no document changes".into(),
        Drift::Changed(documents) => format!("warning: the onchain IDL changes {}", documents.join(", ")),
    }
}

/// Each `<organization>/programs/<program>/program.json` under `root`. An organization without a
/// `programs` folder has none.
fn program_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = |folder: &Path| -> Result<Vec<PathBuf>, String> {
        let listed = std::fs::read_dir(folder).and_then(|entries| entries.map(|entry| Ok(entry?.path())).collect());

        listed.map_err(|error| format!("cannot read `{}`: {error}", folder.display()))
    };
    let programs = entries(root)?
        .into_iter()
        .map(|organization| organization.join("programs"))
        .filter(|programs| programs.is_dir())
        .map(|programs| entries(&programs))
        .collect::<Result<Vec<_>, String>>()?;
    let mut files: Vec<PathBuf> = programs
        .concat()
        .into_iter()
        .map(|program| program.join("program.json"))
        .filter(|path| path.exists())
        .collect();
    files.sort();

    Ok(files)
}

/// Each snapshot's value, by its document id.
fn snapshot_values(tree: &Tree) -> HashMap<String, Value> {
    tree.definitions
        .iter()
        .filter_map(|definition| serde_json::from_str::<Value>(&definition.text).ok())
        .filter_map(|value| Some((value.get("id")?.as_str()?.to_owned(), value)))
        .collect()
}

/// Where `source.json` fetches the main IDL from.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum IdlOrigin {
    /// An onchain IDL account, or the IDL that our own program publishes.
    Onchain,
    /// A published file at this URL.
    Published(String),
}

/// A program file with a main IDL, and the origin and the SHA-256 that its `source.json` records.
pub(crate) struct ProgramFile<'t> {
    path: &'t Path,
    text: &'t str,
    program: Address,
    origin: IdlOrigin,
    vendored_sha256: Option<String>,
}

impl<'t> ProgramFile<'t> {
    pub(crate) fn read(path: &'t Path, text: &'t str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        let program = from_base58(value.pointer("/idl/program")?.as_str()?)?;
        let idl_path = path.parent()?.join(value.pointer("/idl/path")?.as_str()?);
        let source = std::fs::read_to_string(idl_path.parent()?.join("source.json")).ok();
        let source: Option<Value> = source.and_then(|text| serde_json::from_str(&text).ok());
        let url = source.as_ref().and_then(|source| Some(source.pointer("/fetch/url")?.as_str()?.to_owned()));
        let origin = url.map_or(IdlOrigin::Onchain, IdlOrigin::Published);
        let vendored_sha256 = source.and_then(|source| Some(source.get("sha256")?.as_str()?.to_owned()));

        Some(Self { path, text, program, origin, vendored_sha256 })
    }

    pub(crate) fn drift(&self, onchain: &[u8], catalog: &Catalog, snapshots: &HashMap<String, Value>) -> Drift {
        let digest: String = Sha256::digest(onchain).iter().map(|byte| format!("{byte:02x}")).collect();
        if self.vendored_sha256.as_deref() == Some(digest.as_str()) {
            return Drift::Current;
        }

        let Ok(onchain) = std::str::from_utf8(onchain) else { return Drift::Unreadable("not UTF-8".into()) };
        if let Err(reason) = parses(onchain) {
            return Drift::Unreadable(reason);
        }

        let program = ProgramText { text: self.text, path: Some(self.path) };
        let texts =
            idl_texts(program).map(|texts| intents_compiler::IdlTexts { main: Some(onchain.to_owned()), ..texts });
        let resolved = texts.and_then(|texts| resolve_program(program, &texts, catalog));

        match resolved {
            Ok(documents) => Drift::Changed(
                documents
                    .iter()
                    .filter_map(|document| document.value.get("id")?.as_str().map(|id| (id, &document.value)))
                    .filter(|(id, value)| snapshots.get(*id).map(unversioned) != Some(unversioned(value)))
                    .map(|(id, _)| id.to_owned())
                    .collect(),
            ),
            Err(report) => Drift::Unresolved(
                report.diagnostics.first().map(|diagnostic| diagnostic.message.clone()).unwrap_or_default(),
            ),
        }
    }
}

/// The document without its `version`, which `intents compile` computes after the resolution.
fn unversioned(document: &Value) -> Value {
    let mut document = document.clone();
    document.as_object_mut().map(|object| object.remove("version"));

    document
}

/// Whether the text is an Anchor IDL in the current format or a Codama tree.
fn parses(text: &str) -> Result<(), String> {
    let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let codama = value.get("kind").and_then(Value::as_str) == Some("rootNode");
    let anchor =
        value.get("address").is_some() && value.get("metadata").and_then(|metadata| metadata.get("spec")).is_some();

    match codama || anchor {
        true => Ok(()),
        false => Err("a legacy Anchor or Shank IDL".into()),
    }
}

/// The IDL bytes of the Program Metadata account, or else of the Anchor IDL account.
pub(crate) fn onchain_idl(metadata: Option<&[u8]>, anchor: Option<&[u8]>) -> Result<Option<Vec<u8>>, String> {
    match (metadata, anchor) {
        (Some(data), _) => metadata_idl(data).map(Some),
        (None, Some(data)) => anchor_idl(data).map(Some),
        (None, None) => Ok(None),
    }
}

/// An 8-byte discriminator, a 32-byte authority and a `u32` length, then the zlib data.
fn anchor_idl(data: &[u8]) -> Result<Vec<u8>, String> {
    let length = data.get(40..44).and_then(|bytes| <[u8; 4]>::try_from(bytes).ok()).map(u32::from_le_bytes);
    let length = length.and_then(|length| usize::try_from(length).ok()).ok_or("a short Anchor IDL account")?;
    let stored = data.get(44..length.saturating_add(44)).ok_or("a short Anchor IDL account")?;

    inflate(flate2::read::ZlibDecoder::new(stored))
}

/// The compression byte at 84, the `u32` length at 87, and the data at 96.
fn metadata_idl(data: &[u8]) -> Result<Vec<u8>, String> {
    let length = data.get(87..91).and_then(|bytes| <[u8; 4]>::try_from(bytes).ok()).map(u32::from_le_bytes);
    let length = length.and_then(|length| usize::try_from(length).ok()).ok_or("a short Program Metadata account")?;
    let stored = data.get(96..length.saturating_add(96)).ok_or("a short Program Metadata account")?;

    match data.get(84) {
        Some(0) => Ok(stored.to_vec()),
        Some(1) => inflate(flate2::read::GzDecoder::new(stored)),
        Some(2) => inflate(flate2::read::ZlibDecoder::new(stored)),
        _ => Err("an unknown Program Metadata compression".into()),
    }
}

fn inflate(mut decoder: impl std::io::Read) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    decoder.read_to_end(&mut bytes).map_err(|error| error.to_string())?;

    Ok(bytes)
}

/// The canonical Program Metadata account of the program's `idl` seed.
pub(crate) fn metadata_address(program: &Address) -> Result<Address, String> {
    let mut seed = [0u8; 16];
    seed.iter_mut().zip(b"idl").for_each(|(slot, byte)| *slot = *byte);
    let metadata = from_base58(PROGRAM_METADATA).ok_or("the Program Metadata address does not decode")?;

    find_program_address(&[&program.0, &seed], &metadata).map_err(|error| error.to_string())
}

/// The account that Anchor derives with the seed `anchor:idl` from the program's signer address.
pub(crate) fn anchor_idl_address(program: &Address) -> Result<Address, String> {
    let base = find_program_address(&[], program).map_err(|error| error.to_string())?;
    let digest = Sha256::new().chain_update(base.0).chain_update(b"anchor:idl").chain_update(program.0).finalize();

    Ok(Address(digest.into()))
}

#[cfg(test)]
mod tests;
