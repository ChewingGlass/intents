//! The parts of an IDL that the resolver reads. An Anchor IDL and a Codama tree both read into this
//! model, so the lowering does not know which format it came from.
//!
//! A construct that has no static form reads as `Unsupported` with the IDL node path. The resolver
//! refuses it only when an entry uses that instruction.

use super::{anchor, codama};

pub(crate) struct Idl {
    pub program: String,
    pub instructions: Vec<IdlInstruction>,
}

pub(crate) struct IdlInstruction {
    pub name: String,
    pub discriminator: Vec<u8>,
    pub accounts: Vec<IdlAccount>,
    pub data: Vec<DataField>,
    /// The display text, with `${data.<path>}` and `${accounts.<name>}` placeholders.
    pub message: Option<String>,
    /// A construct of the instruction that has no static form, with its IDL node path.
    pub unsupported: Option<String>,
}

pub(crate) struct IdlAccount {
    pub name: String,
    pub writable: bool,
    /// `None` when either a signer or a plain account may stand here.
    pub signer: Option<bool>,
    pub default: Option<AccountDefault>,
}

pub(crate) enum AccountDefault {
    Address(String),
    Account(String),
    Pda { program: Option<SeedValue>, seeds: Vec<SeedValue> },
    Unsupported(String),
}

pub(crate) enum SeedValue {
    Bytes(Vec<u8>),
    Account(String),
    Data { path: String, field_type: FieldType },
    Unsupported(String),
}

/// One field of the instruction data, in order. A struct field reads as its own fields, with the
/// path joined by `.`.
pub(crate) struct DataField {
    pub path: String,
    pub field_type: FieldType,
    /// The bytes of a field that the IDL fixes, such as a discriminator field.
    pub constant: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FieldType {
    /// An integer, by the name of its little-endian encoding.
    Integer(&'static str),
    Boolean,
    PublicKey,
    /// A string with a `u32` length prefix.
    String,
    /// An option with a one-byte tag.
    Option(Box<FieldType>),
    Unsupported(String),
}

impl FieldType {
    /// The encoding of a value of this type, or `None` for a type that has none.
    pub fn encoding(&self) -> Option<&'static str> {
        match self {
            Self::Integer(encoding) => Some(encoding),
            Self::Boolean => Some("bool"),
            Self::PublicKey => Some("address"),
            Self::String | Self::Option(_) => Some("borsh"),
            Self::Unsupported(_) => None,
        }
    }
}

/// The integer encodings by Codama's format name, which Anchor shares.
pub(crate) fn integer(format: &str) -> Option<FieldType> {
    let encoding = match format {
        "u8" => "u8",
        "u16" => "u16le",
        "u32" => "u32le",
        "u64" => "u64le",
        "u128" => "u128le",
        "i8" => "i8",
        "i16" => "i16le",
        "i32" => "i32le",
        "i64" => "i64le",
        "i128" => "i128le",
        _ => return None,
    };

    Some(FieldType::Integer(encoding))
}

impl Idl {
    /// Reads a Codama tree, which has `"kind": "rootNode"`, or else an Anchor IDL.
    pub fn parse(text: &str) -> Result<Self, String> {
        let value: serde_json::Value = serde_json::from_str(text).map_err(|error| error.to_string())?;

        match value.get("kind").and_then(serde_json::Value::as_str) {
            Some("rootNode") => codama::read(value),
            _ => anchor::read(value),
        }
    }

    pub fn instruction(&self, name: &str) -> Option<&IdlInstruction> {
        self.instructions.iter().find(|instruction| instruction.name == name)
    }
}

/// The bytes of an even-length hex text, or `None` for any other text.
pub(crate) fn hex(text: &str) -> Option<Vec<u8>> {
    (0..text.len())
        .step_by(2)
        .map(|at| text.get(at..at.checked_add(2)?).and_then(|pair| u8::from_str_radix(pair, 16).ok()))
        .collect()
}
