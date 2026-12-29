//! The parts of an IDL that the resolver reads. An Anchor IDL and a Codama tree both read into this
//! model, so the lowering does not know which format it came from.
//!
//! A construct that has no static form reads as a [`Refusal`]. The resolver refuses it only when an
//! entry uses that instruction.

use super::layout::{self, AccountLayout};
use super::{anchor, codama};
use crate::diagnostic::{Feature, Remedy};

/// A construct that has no static form, the IDL node that holds it, and where the author fixes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub node: String,
    pub construct: String,
    pub remedy: Remedy,
}

impl Refusal {
    pub fn builder(node: &str, construct: impl Into<String>) -> Self {
        Self { node: node.to_owned(), construct: construct.into(), remedy: Remedy::Builder }
    }

    pub fn feature(node: &str, construct: impl Into<String>, feature: Feature) -> Self {
        Self { node: node.to_owned(), construct: construct.into(), remedy: Remedy::Feature(feature) }
    }

    pub fn json(node: &str, construct: impl Into<String>, fix: &'static str) -> Self {
        Self { node: node.to_owned(), construct: construct.into(), remedy: Remedy::Json(fix) }
    }
}

pub(crate) struct Idl {
    pub program: String,
    pub instructions: Vec<IdlInstruction>,
    pub accounts: Vec<AccountLayout>,
    /// The PDAs that a Codama tree names on their own, each as a [`AccountDefault::Pda`] whose seeds
    /// name the PDA's variable seeds.
    pub pdas: Vec<(String, AccountDefault)>,
}

pub(crate) struct IdlInstruction {
    pub name: String,
    pub discriminator: Vec<u8>,
    pub accounts: Vec<IdlAccount>,
    pub data: Vec<DataField>,
    /// The list of accounts after the named ones, which an entry fixes in `remainingAccounts`.
    pub remaining: Option<RemainingAccounts>,
    /// What stands in the slot of an optional account that the entry sets to `null`.
    pub absent: Absent,
    /// The display text, with `${data.<path>}` and `${accounts.<name>}` placeholders.
    pub message: Option<String>,
    /// A construct of the instruction that has no static form.
    pub unsupported: Option<Refusal>,
}

/// The slot of an absent optional account: the program's address, or no account at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Absent {
    ProgramId,
    Omitted,
}

/// The roles of each remaining account. `signer` is `None` when either may stand there.
pub(crate) struct RemainingAccounts {
    pub name: String,
    pub writable: bool,
    pub signer: Option<bool>,
}

pub(crate) struct IdlAccount {
    pub name: String,
    /// The entry may set the account to `null`, which leaves it [`Absent`].
    pub optional: bool,
    pub writable: bool,
    /// `None` when either a signer or a plain account may stand here.
    pub signer: Option<bool>,
    pub default: Option<AccountDefault>,
}

pub(crate) enum AccountDefault {
    Address(String),
    Account(String),
    Pda { program: Option<SeedValue>, seeds: Vec<SeedValue> },
    Unsupported(Refusal),
}

pub(crate) enum SeedValue {
    Bytes(Vec<u8>),
    Account(String),
    Data { path: String, field_type: FieldType },
    Unsupported(Refusal),
}

/// One field of the instruction data, in order. A struct field reads as its own fields, with the
/// path joined by `.`.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// A UTF-8 string with no length prefix, as the last field. It runs to the end of the data.
    Utf8Rest,
    /// An option with a one-byte tag.
    Option(Box<FieldType>),
    /// A value that only `borsh` writes whole, such as a vector or Anchor `bytes`.
    Borsh,
    /// An enum with a one-byte tag. The entry names the variant in `data`.
    Enum(Vec<Variant>),
    Unsupported(Refusal),
}

/// One variant of an enum, with its fields at the paths below the enum's path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Variant {
    pub name: String,
    pub fields: Vec<DataField>,
}

impl DataField {
    /// The paths of this field and of every field below it, in every variant.
    pub fn paths(&self) -> Vec<&str> {
        let below = match &self.field_type {
            FieldType::Enum(variants) => {
                variants.iter().flat_map(|variant| &variant.fields).flat_map(DataField::paths).collect()
            }
            FieldType::Integer(_)
            | FieldType::Boolean
            | FieldType::PublicKey
            | FieldType::String
            | FieldType::Utf8Rest
            | FieldType::Option(_)
            | FieldType::Borsh
            | FieldType::Unsupported(_) => Vec::new(),
        };

        std::iter::once(self.path.as_str()).chain(below).collect()
    }
}

impl FieldType {
    /// The encoding of a value of this type, or `None` for a type that has none.
    pub fn encoding(&self) -> Option<&'static str> {
        match self {
            Self::Integer(encoding) => Some(encoding),
            Self::Boolean => Some("bool"),
            Self::PublicKey => Some("address"),
            Self::Utf8Rest => Some("utf8"),
            Self::String | Self::Option(_) | Self::Borsh => Some("borsh"),
            Self::Enum(_) | Self::Unsupported(_) => None,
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

impl IdlInstruction {
    /// Whether some data field, in any variant, has `path`.
    pub fn has_field(&self, path: &str) -> bool {
        self.data.iter().any(|field| field.paths().contains(&path))
    }
}

impl Idl {
    /// Reads a Codama tree, which has `"kind": "rootNode"`, or else an Anchor IDL.
    pub fn parse(text: &str) -> Result<Self, String> {
        let value: serde_json::Value = serde_json::from_str(text).map_err(|error| error.to_string())?;

        let accounts = layout::accounts(&value);
        let idl = match value.get("kind").and_then(serde_json::Value::as_str) {
            Some("rootNode") => codama::read(value),
            _ => anchor::read(value),
        };

        idl.map(|idl| Self { accounts, ..idl })
    }

    pub fn instruction(&self, name: &str) -> Option<&IdlInstruction> {
        self.instructions.iter().find(|instruction| instruction.name == name)
    }

    pub fn account(&self, name: &str) -> Option<&AccountLayout> {
        self.accounts.iter().find(|layout| layout.name == name)
    }

    /// Whether the IDL has an instruction, an account or a PDA of this name.
    pub fn names(&self, name: &str) -> bool {
        self.instruction(name).is_some() || self.account(name).is_some() || self.pdas.iter().any(|(pda, _)| pda == name)
    }
}
