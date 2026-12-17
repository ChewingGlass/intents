//! Reads an Anchor IDL (spec `0.1.0`) into the resolver's model.
//!
//! The IDL's enums belong to another crate and can gain variants. A construct that this reader does
//! not name reads as unsupported, and the resolver refuses it.
#![allow(clippy::wildcard_enum_match_arm, reason = "the IDL enums are foreign; an unnamed construct is refused")]

use anchor_lang_idl_spec as spec;
use spec::{IdlInstructionAccountItem, IdlSeed, IdlType, IdlTypeDefTy};

use super::idl::{
    integer, AccountDefault, DataField, FieldType, Idl, IdlAccount, IdlInstruction, Refusal, SeedValue, Variant,
};
use crate::diagnostic::Feature;

pub(crate) fn read(value: serde_json::Value) -> Result<Idl, String> {
    let idl: spec::Idl = serde_json::from_value(value).map_err(|error| format!("not an Anchor IDL: {error}"))?;
    let instructions = idl.instructions.iter().map(|instruction| read_instruction(&idl, instruction)).collect();

    Ok(Idl { program: idl.address.clone(), instructions })
}

fn read_instruction(idl: &spec::Idl, instruction: &spec::IdlInstruction) -> IdlInstruction {
    let node = format!("instructions.{}", instruction.name);
    let data: Vec<DataField> = instruction
        .args
        .iter()
        .flat_map(|arg| fields(idl, &arg.name, &arg.ty, &format!("{node}.args.{}", arg.name)))
        .collect();
    let accounts: Vec<IdlAccount> = instruction
        .accounts
        .iter()
        .filter_map(|item| match item {
            IdlInstructionAccountItem::Single(account) => Some(read_account(account, &data, &node)),
            IdlInstructionAccountItem::Composite(_) => None,
        })
        .collect();
    let composite = instruction.accounts.iter().any(|item| matches!(item, IdlInstructionAccountItem::Composite(_)));
    let optional = instruction.accounts.iter().find_map(|item| match item {
        IdlInstructionAccountItem::Single(account) if account.optional => Some(account.name.as_str()),
        IdlInstructionAccountItem::Single(_) | IdlInstructionAccountItem::Composite(_) => None,
    });

    let unsupported = match (composite, optional) {
        (true, _) => Some(Refusal::builder(&format!("{node}.accounts"), "a composite account list")),
        (false, Some(name)) => Some(Refusal::json(
            &format!("{node}.accounts.{name}"),
            "an optional account",
            "write the entry with an explicit \"recipe\" for each presence case",
        )),
        (false, None) => None,
    };

    IdlInstruction {
        name: instruction.name.clone(),
        discriminator: instruction.discriminator.clone(),
        accounts,
        data,
        remaining: None,
        message: None,
        unsupported,
    }
}

fn read_account(account: &spec::IdlInstructionAccount, data: &[DataField], node: &str) -> IdlAccount {
    let node = format!("{node}.accounts.{}", account.name);
    let default = match (&account.address, &account.pda) {
        (Some(address), _) => Some(AccountDefault::Address(address.clone())),
        (None, Some(pda)) => Some(AccountDefault::Pda {
            program: pda.program.as_ref().map(|seed| read_seed(seed, data, &node)),
            seeds: pda.seeds.iter().map(|seed| read_seed(seed, data, &node)).collect(),
        }),
        (None, None) => None,
    };

    IdlAccount { name: account.name.clone(), writable: account.writable, signer: Some(account.signer), default }
}

fn read_seed(seed: &IdlSeed, data: &[DataField], node: &str) -> SeedValue {
    match seed {
        IdlSeed::Const(constant) => SeedValue::Bytes(constant.value.clone()),
        IdlSeed::Account(account) if !account.path.contains('.') => SeedValue::Account(account.path.clone()),
        IdlSeed::Account(account) => SeedValue::Unsupported(Refusal::json(
            &format!("{node}.pda"),
            format!("the nested seed `{}`", account.path),
            "set the account in \"accounts\"",
        )),
        IdlSeed::Arg(arg) => match data.iter().find(|field| field.path == arg.path) {
            Some(field) => SeedValue::Data { path: arg.path.clone(), field_type: field.field_type.clone() },
            None => SeedValue::Unsupported(Refusal::builder(
                &format!("{node}.pda"),
                format!("the seed `{}` names no argument", arg.path),
            )),
        },
    }
}

/// The fields of one argument, with a struct read as its own fields.
fn fields(idl: &spec::Idl, path: &str, idl_type: &IdlType, node: &str) -> Vec<DataField> {
    let defined = match idl_type {
        IdlType::Defined { name, .. } => idl.types.iter().find(|defined| &defined.name == name),
        _ => None,
    };

    let field_type = match defined.map(|defined| &defined.ty) {
        Some(IdlTypeDefTy::Struct { fields: Some(defined) }) => return defined_fields(idl, path, defined, node),
        Some(IdlTypeDefTy::Enum { variants }) => FieldType::Enum(
            variants
                .iter()
                .map(|variant| Variant {
                    name: variant.name.clone(),
                    fields: variant
                        .fields
                        .as_ref()
                        .map(|defined| defined_fields(idl, path, defined, node))
                        .unwrap_or_default(),
                })
                .collect(),
        ),
        _ => field_type(idl_type, node),
    };

    vec![DataField { path: path.to_owned(), field_type, constant: None }]
}

/// The fields of a struct or of an enum variant, below `path`. A variant that holds one struct reads
/// as the fields of that struct.
fn defined_fields(idl: &spec::Idl, path: &str, defined: &spec::IdlDefinedFields, node: &str) -> Vec<DataField> {
    match defined {
        spec::IdlDefinedFields::Named(named) => named
            .iter()
            .flat_map(|field| {
                fields(idl, &format!("{path}.{}", field.name), &field.ty, &format!("{node}.{}", field.name))
            })
            .collect(),
        spec::IdlDefinedFields::Tuple(types) if types.len() == 1 => {
            types.iter().flat_map(|inner| fields(idl, path, inner, node)).collect()
        }
        spec::IdlDefinedFields::Tuple(types) => types
            .iter()
            .enumerate()
            .flat_map(|(at, inner)| fields(idl, &format!("{path}.{at}"), inner, &format!("{node}.{at}")))
            .collect(),
    }
}

fn field_type(idl_type: &IdlType, node: &str) -> FieldType {
    let named = |name: &str| integer(name).unwrap_or_else(|| FieldType::Unsupported(Refusal::builder(node, name)));

    match idl_type {
        IdlType::Bool => FieldType::Boolean,
        IdlType::U8 => named("u8"),
        IdlType::I8 => named("i8"),
        IdlType::U16 => named("u16"),
        IdlType::I16 => named("i16"),
        IdlType::U32 => named("u32"),
        IdlType::I32 => named("i32"),
        IdlType::U64 => named("u64"),
        IdlType::I64 => named("i64"),
        IdlType::U128 => named("u128"),
        IdlType::I128 => named("i128"),
        IdlType::Pubkey => FieldType::PublicKey,
        IdlType::String => FieldType::String,
        IdlType::Option(inner) => FieldType::Option(Box::new(field_type(inner, node))),
        IdlType::Bytes | IdlType::Vec(_) => FieldType::Borsh,
        IdlType::Array(_, _) => FieldType::Unsupported(Refusal::feature(node, "a fixed array", Feature::FixedSizes)),
        other => FieldType::Unsupported(Refusal::builder(node, format!("the type {other:?}"))),
    }
}
