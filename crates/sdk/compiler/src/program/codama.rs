//! Reads a Codama v2 tree into the resolver's model.
//!
//! The IDL's enums belong to another crate and can gain variants. A construct that this reader does
//! not name reads as unsupported, and the resolver refuses it.
#![allow(clippy::wildcard_enum_match_arm, reason = "the IDL enums are foreign; an unnamed construct is refused")]

use codama_nodes::{
    BytesEncoding, ConstantPdaSeedValue, DefaultValueStrategy, DiscriminatorNode, Endianness, HasKind,
    InstructionAccountNode, InstructionInputValueNode, InstructionNode, IntegerTypeNode, IsSigner,
    OptionalAccountStrategy, PdaNode, PdaSeedNode, PdaSeedValueValue, PdaValueNode, PdaValuePda, PdaValueProgramId,
    ProgramNode, RootNode, Text, TransformNode, TypeNode, ValueNode,
};

use super::idl::{
    integer, Absent, AccountDefault, DataField, FieldType, Idl, IdlAccount, IdlInstruction, Refusal, RemainingAccounts,
    SeedValue,
};
use crate::diagnostic::Feature;
use crate::encoding::hex;

pub(crate) fn read(value: serde_json::Value) -> Result<Idl, String> {
    let root: RootNode = serde_json::from_value(value).map_err(|error| format!("not a Codama v2 tree: {error}"))?;
    let program = &root.program;
    let instructions = program.instructions.iter().map(|instruction| read_instruction(program, instruction)).collect();

    let pdas = program.pdas.iter().map(|pda| (pda.identifier.as_ref().to_owned(), named_pda(program, pda))).collect();

    Ok(Idl { program: program.public_key.clone(), instructions, accounts: Vec::new(), pdas })
}

/// A PDA node on its own. An address seed is an account seed of its name, and any other variable seed
/// is a data seed of its name and type.
fn named_pda(program: &ProgramNode, pda: &PdaNode) -> AccountDefault {
    let node = format!("[pdaNode]{}", pda.identifier.as_ref());
    let seeds = pda
        .seeds
        .iter()
        .map(|seed| match seed {
            PdaSeedNode::Constant(constant) => constant_seed(&constant.value, program, &node),
            PdaSeedNode::Variable(variable) => match &*variable.r#type {
                TypeNode::PublicKey(_) => SeedValue::Account(variable.identifier.as_ref().to_owned()),
                other => SeedValue::Data {
                    path: variable.identifier.as_ref().to_owned(),
                    field_type: field_type(other, &node),
                },
            },
            other => SeedValue::Unsupported(Refusal::builder(&node, other.kind())),
        })
        .collect();

    AccountDefault::Pda { program: pda.program_id.as_deref().map(|key| key_seed(key, &node)), seeds }
}

fn read_instruction(program: &ProgramNode, instruction: &InstructionNode) -> IdlInstruction {
    let name = instruction.identifier.as_ref().to_owned();
    let node = format!("[instructionNode]{name}");
    let data = match &*instruction.data {
        Some(TypeNode::Struct(data)) => {
            data.fields.iter().flat_map(|field| struct_field(field, "", &node)).collect::<Vec<_>>()
        }
        Some(other) => vec![unsupported_field(Refusal::builder(&format!("{node}.data"), other.kind()))],
        None => Vec::new(),
    };
    let data = rest_string_last(data, &node);
    let accounts = instruction.accounts.iter().map(|account| read_account(program, account, &data, &node)).collect();
    let (discriminator, discriminator_unsupported) = discriminator(instruction, &node);

    // An optional list of remaining accounts, such as multisig signers, is empty in a static recipe.
    let required_remaining = instruction.remaining_accounts.iter().any(|remaining| remaining.is_optional != Some(true));
    let unsupported =
        discriminator_unsupported.or(required_remaining.then(|| Refusal::builder(&node, "remaining accounts")));
    let absent = match instruction.optional_account_strategy {
        Some(OptionalAccountStrategy::Omitted) => Absent::Omitted,
        _ => Absent::ProgramId,
    };

    let remaining = instruction.remaining_accounts.first().map(|remaining| RemainingAccounts {
        name: remaining.identifier.as_ref().to_owned(),
        writable: remaining.is_writable == Some(true),
        signer: match remaining.is_signer {
            Some(IsSigner::True) => Some(true),
            Some(IsSigner::False) | None => Some(false),
            Some(_) => None,
        },
    });

    IdlInstruction {
        name,
        discriminator,
        accounts,
        data,
        remaining,
        absent,
        message: display_text(instruction),
        unsupported,
    }
}

/// The fields, with a string that has no length prefix refused unless it is the last field.
fn rest_string_last(data: Vec<DataField>, node: &str) -> Vec<DataField> {
    let last = data.len().saturating_sub(1);

    data.into_iter()
        .enumerate()
        .map(|(at, field)| match field.field_type == FieldType::Utf8Rest && at != last {
            true => {
                let refusal =
                    Refusal::feature(&format!("{node}.data.{}", field.path), "stringTypeNode", Feature::SizePrefixes);
                DataField { field_type: FieldType::Unsupported(refusal), ..field }
            }
            false => field,
        })
        .collect()
}

/// The constant prefix, and a construct that has no static form. A field discriminator needs no
/// prefix, because its field holds a constant.
fn discriminator(instruction: &InstructionNode, node: &str) -> (Vec<u8>, Option<Refusal>) {
    instruction.discriminators.iter().fold((Vec::new(), None), |(prefix, unsupported), discriminator| {
        match discriminator {
            DiscriminatorNode::Field(_) => (prefix, unsupported),
            DiscriminatorNode::Constant(constant) => {
                match (constant.offset, constant_bytes(&constant.constant.value)) {
                    (0, Some(bytes)) => (bytes, unsupported),
                    _ => (prefix, Some(Refusal::builder(node, "a constant discriminator that is not hex at offset 0"))),
                }
            }
            other => (prefix, Some(Refusal::builder(node, other.kind()))),
        }
    })
}

fn display_text(instruction: &InstructionNode) -> Option<String> {
    match instruction.display.as_ref()?.interpolated_intent.as_ref()? {
        Text::String(text) => Some(text.clone()),
        Text::Node(node) => Some(node.content.clone()),
    }
}

fn read_account(program: &ProgramNode, account: &InstructionAccountNode, data: &[DataField], node: &str) -> IdlAccount {
    let name = account.identifier.as_ref().to_owned();
    let node = format!("{node}.[instructionAccountNode]{name}");
    let signer = match account.is_signer {
        IsSigner::True => Some(true),
        IsSigner::False => Some(false),
        _ => None,
    };
    let default = (*account.default_value).as_ref().map(|value| account_default(program, value, data, &node));

    IdlAccount { name, optional: account.is_optional == Some(true), writable: account.is_writable, signer, default }
}

fn account_default(
    program: &ProgramNode,
    value: &InstructionInputValueNode,
    data: &[DataField],
    node: &str,
) -> AccountDefault {
    match value {
        InstructionInputValueNode::PublicKeyValue(key) => AccountDefault::Address(key.public_key.clone()),
        InstructionInputValueNode::ProgramIdValue(_) => AccountDefault::Address(program.public_key.clone()),
        InstructionInputValueNode::AccountValue(account) => {
            AccountDefault::Account(account.identifier.as_ref().to_owned())
        }
        InstructionInputValueNode::PdaValue(pda) => pda_default(program, pda, data, node),
        InstructionInputValueNode::AccountBumpValue(_) => {
            AccountDefault::Unsupported(Refusal::feature(node, "accountBumpValueNode", Feature::AccountBump))
        }
        other => AccountDefault::Unsupported(Refusal::json(node, other.kind(), "set the account in \"accounts\"")),
    }
}

fn pda_default(program: &ProgramNode, value: &PdaValueNode, data: &[DataField], node: &str) -> AccountDefault {
    let pda: Option<&PdaNode> = match &*value.pda {
        PdaValuePda::Pda(pda) => Some(pda),
        PdaValuePda::PdaLink(link) => program.pdas.iter().find(|pda| pda.identifier == link.identifier),
        _ => None,
    };
    let Some(pda) = pda else {
        return AccountDefault::Unsupported(Refusal::builder(node, "a link to a missing pdaNode"));
    };

    let program_id = match &*value.program_id {
        Some(PdaValueProgramId::AccountValue(account)) => {
            Some(SeedValue::Account(account.identifier.as_ref().to_owned()))
        }
        Some(_) => Some(SeedValue::Unsupported(Refusal::builder(node, "a program that is not an account"))),
        None => pda.program_id.as_deref().map(|key| key_seed(key, node)),
    };
    let seeds = pda
        .seeds
        .iter()
        .map(|seed| match seed {
            PdaSeedNode::Constant(constant) => constant_seed(&constant.value, program, node),
            PdaSeedNode::Variable(variable) => {
                let bound = value.seeds.iter().find(|bound| bound.identifier == variable.identifier);
                variable_seed(bound.map(|bound| &*bound.value), data, node)
            }
            other => SeedValue::Unsupported(Refusal::builder(node, other.kind())),
        })
        .collect();

    AccountDefault::Pda { program: program_id, seeds }
}

fn constant_seed(value: &ConstantPdaSeedValue, program: &ProgramNode, node: &str) -> SeedValue {
    match value {
        ConstantPdaSeedValue::StringValue(text) => SeedValue::Bytes(text.string.as_bytes().to_vec()),
        ConstantPdaSeedValue::PublicKeyValue(key) => key_seed(&key.public_key, node),
        ConstantPdaSeedValue::ProgramIdValue(_) => key_seed(&program.public_key, node),
        ConstantPdaSeedValue::BytesValue(bytes) if bytes.encoding == BytesEncoding::Base16 => hex(&bytes.data)
            .ok()
            .map_or_else(|| SeedValue::Unsupported(Refusal::builder(node, "bad hex")), SeedValue::Bytes),
        other => SeedValue::Unsupported(Refusal::builder(node, format!("a constant seed {}", other.kind()))),
    }
}

fn variable_seed(value: Option<&PdaSeedValueValue>, data: &[DataField], node: &str) -> SeedValue {
    match value {
        Some(PdaSeedValueValue::AccountValue(account)) => SeedValue::Account(account.identifier.as_ref().to_owned()),
        Some(PdaSeedValueValue::DataValue(path)) => match data.iter().find(|field| field.path == path.path.as_str()) {
            Some(field) => SeedValue::Data { path: field.path.clone(), field_type: field.field_type.clone() },
            None => {
                SeedValue::Unsupported(Refusal::builder(node, format!("the seed `{}` names no data field", path.path)))
            }
        },
        Some(other) => SeedValue::Unsupported(Refusal::builder(node, format!("a variable seed {}", other.kind()))),
        None => SeedValue::Unsupported(Refusal::builder(node, "a variable seed with no value")),
    }
}

fn struct_field(field: &codama_nodes::StructFieldTypeNode, prefix: &str, node: &str) -> Vec<DataField> {
    let path = format!("{prefix}{}", field.identifier.as_ref());
    let node = format!("{node}.data.{path}");

    match &*field.r#type {
        TypeNode::Struct(inner) => {
            inner.fields.iter().flat_map(|inner| struct_field(inner, &format!("{path}."), &node)).collect()
        }
        other => {
            let field_type = field_type(other, &node);
            let omitted = field.default_value_strategy == Some(DefaultValueStrategy::Omitted);
            let constant =
                (*field.default_value).as_ref().filter(|_| omitted).map(|value| match (value, &field_type) {
                    (ValueNode::Integer(value), FieldType::Integer(encoding)) => {
                        integer_bytes(&value.value.to_string(), encoding)
                    }
                    (ValueNode::Bytes(_), _) if matches!(other, TypeNode::Bytes(_)) => constant_bytes(value),
                    _ => None,
                });

            match constant {
                Some(None) => {
                    vec![unsupported_field(Refusal::builder(&node, "a constant that is not an integer or hex bytes"))]
                }
                Some(bytes) => vec![DataField { path, field_type, constant: bytes }],
                None => vec![DataField { path, field_type, constant: None }],
            }
        }
    }
}

fn field_type(type_node: &TypeNode, node: &str) -> FieldType {
    let unsupported = || FieldType::Unsupported(type_refusal(type_node, node));

    match type_node {
        TypeNode::Integer(integer_node) => scalar_integer(integer_node).unwrap_or_else(unsupported),
        TypeNode::Boolean(boolean) if boolean.transforms.is_empty() && is_u8(&boolean.size) => FieldType::Boolean,
        TypeNode::PublicKey(key) if key.transforms.is_empty() => FieldType::PublicKey,
        TypeNode::String(text) if text.encoding == BytesEncoding::Utf8 && has_u32_prefix(&text.transforms) => {
            FieldType::String
        }
        TypeNode::String(text) if text.encoding == BytesEncoding::Utf8 && text.transforms.is_empty() => {
            FieldType::Utf8Rest
        }
        TypeNode::Option(option)
            if option.fixed != Some(true) && option.transforms.is_empty() && is_u8(&option.prefix) =>
        {
            FieldType::Option(Box::new(field_type(&option.item, node)))
        }
        _ => unsupported(),
    }
}

fn scalar_integer(node: &IntegerTypeNode) -> Option<FieldType> {
    let little_endian = node.endian != Some(Endianness::Be);
    let format = serde_json::to_value(node.format).ok()?;

    integer(format.as_str()?).filter(|_| little_endian && node.transforms.is_empty())
}

fn is_u8(node: &IntegerTypeNode) -> bool {
    scalar_integer(node) == Some(FieldType::Integer("u8"))
}

fn has_u32_prefix(transforms: &[TransformNode]) -> bool {
    matches!(transforms, [TransformNode::SizePrefix(prefix)] if scalar_integer(&prefix.prefix) == Some(FieldType::Integer("u32le")))
}

fn unsupported_field(refusal: Refusal) -> DataField {
    DataField { path: String::new(), field_type: FieldType::Unsupported(refusal), constant: None }
}

/// The static feature that a type with no static form needs, by the census of design section 2.4.
fn type_refusal(type_node: &TypeNode, node: &str) -> Refusal {
    let feature = match type_node {
        TypeNode::Integer(integer) if integer.endian == Some(Endianness::Be) => Some(Feature::BigEndianIntegers),
        TypeNode::String(text) => Some(prefix_feature(&text.transforms)),
        TypeNode::Bytes(bytes) => Some(prefix_feature(&bytes.transforms)),
        _ => None,
    };

    match feature {
        Some(feature) => Refusal::feature(node, type_node.kind(), feature),
        None => Refusal::builder(node, type_node.kind()),
    }
}

fn prefix_feature(transforms: &[TransformNode]) -> Feature {
    match transforms.iter().any(|transform| matches!(transform, TransformNode::FixedSize(_))) {
        true => Feature::FixedSizes,
        false => Feature::SizePrefixes,
    }
}

/// The little-endian bytes of a decimal integer at the width of `encoding`.
fn integer_bytes(decimal: &str, encoding: &str) -> Option<Vec<u8>> {
    let width = match encoding.trim_start_matches(['u', 'i']).trim_end_matches("le") {
        "8" => 1,
        "16" => 2,
        "32" => 4,
        "64" => 8,
        "128" => 16,
        _ => return None,
    };
    let bytes = match encoding.starts_with('i') {
        true => decimal.parse::<i128>().ok()?.to_le_bytes(),
        false => decimal.parse::<u128>().ok()?.to_le_bytes(),
    };

    bytes.get(..width).map(<[u8]>::to_vec)
}

fn constant_bytes(value: &ValueNode) -> Option<Vec<u8>> {
    match value {
        ValueNode::Bytes(bytes) if bytes.encoding == BytesEncoding::Base16 => hex(&bytes.data).ok(),
        _ => None,
    }
}

fn key_seed(key: &str, node: &str) -> SeedValue {
    match bs58::decode(key).into_vec() {
        Ok(bytes) if bytes.len() == 32 => SeedValue::Bytes(bytes),
        _ => SeedValue::Unsupported(Refusal::builder(node, format!("the public key `{key}` does not decode"))),
    }
}
