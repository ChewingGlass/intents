//! An address that names the PDA of an IDL instruction account, or a PDA that a Codama tree names
//! on its own, so that an entry states only the values of its seeds:
//!
//! ```json
//! { "pda": { "instruction": "whirlpools.increase_liquidity", "account": "position",
//!            "seeds": { "position_mint": "{inputs.position}" } } }
//! { "pda": { "name": "programMetadata.canonical", "seeds": { "program": "{inputs.program}" } } }
//! ```
//!
//! The resolver writes the `pda` that a hand-written recipe holds: the program, then each seed in the
//! order of the IDL. A constant seed takes its bytes from the IDL. A seed that names an account or an
//! argument of the instruction takes its value from `seeds`, as a text in the seed's encoding or as a
//! segment object that replaces it. `program` replaces the program that the IDL derives the address
//! under.
//!
//! The expansion runs on the entry before it lowers, so every recipe form can name such a PDA.

use serde_json::{json, Map, Value};

use super::idl::{AccountDefault, FieldType, Idl, SeedValue};
use super::idls::{Idls, NamedInstruction};
use super::include::RawEntry;
use super::lower::constant_segment;
use crate::suggest::closest;

/// The entry with each PDA reference written as the PDA that it names.
pub(super) fn expand_entry(raw: &RawEntry, idls: &Idls) -> Result<RawEntry, String> {
    let object = raw
        .object
        .iter()
        .map(|(key, value)| Ok((key.clone(), expand(value, idls)?)))
        .collect::<Result<Map<String, Value>, String>>()?;

    Ok(RawEntry { key: raw.key.clone(), object, origin: raw.origin.clone() })
}

fn expand(value: &Value, idls: &Idls) -> Result<Value, String> {
    match value {
        Value::Object(object) => object
            .iter()
            .map(|(key, inner)| match (key.as_str(), inner.get("instruction").or(inner.get("name"))) {
                ("pda", Some(_)) => Ok((key.clone(), Reference::read(inner)?.pda(idls)?)),
                _ => Ok((key.clone(), expand(inner, idls)?)),
            })
            .collect::<Result<Map<String, Value>, String>>()
            .map(Value::Object),
        Value::Array(list) => list.iter().map(|inner| expand(inner, idls)).collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Ok(value.clone()),
    }
}

/// A `pda` that names an IDL instruction account or a named PDA, each as `<idl>.<item>`.
struct Reference<'v> {
    source: Source<'v>,
    seeds: Map<String, Value>,
    program: Option<&'v Value>,
}

enum Source<'v> {
    Account { instruction: &'v str, account: &'v str },
    Named(&'v str),
}

impl<'v> Reference<'v> {
    fn read(value: &'v Value) -> Result<Self, String> {
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        let known = ["instruction", "account", "name", "seeds", "program"];

        if let Some(key) =
            value.as_object().into_iter().flatten().map(|(key, _)| key).find(|key| !known.contains(&key.as_str()))
        {
            return Err(format!("a PDA reference has no key `{key}`"));
        }

        let source = match (text("name"), text("instruction"), text("account")) {
            (Some(name), None, None) => Source::Named(name),
            (None, Some(instruction), Some(account)) => Source::Account { instruction, account },
            _ => return Err("a PDA reference names an `instruction` and its `account`, or a PDA `name`".into()),
        };

        Ok(Self {
            source,
            seeds: value.get("seeds").and_then(Value::as_object).cloned().unwrap_or_default(),
            program: value.get("program"),
        })
    }

    fn pda(&self, idls: &Idls) -> Result<Value, String> {
        let PdaSource { idl, named, default } = self.source.default(idls)?;
        let Some(AccountDefault::Pda { program, seeds }) = default else {
            return Err(format!("the IDL gives {named} no PDA"));
        };

        let program = match (self.program, program) {
            (Some(stated), _) => stated.clone(),
            (None, None) => Value::from(idl.program.clone()),
            (None, Some(seed)) => self.program_seed(seed, idl, &named)?,
        };
        let written = seeds.iter().map(|seed| self.seed(seed, &named)).collect::<Result<Vec<Value>, String>>()?;
        let unused = self.seeds.keys().find(|name| !self.names_a_seed(name, seeds));

        match unused {
            Some(name) => Err(format!("{named} has no seed `{name}`")),
            None => Ok(json!({ "program": program, "seeds": written })),
        }
    }

    fn names_a_seed(&self, name: &str, seeds: &[SeedValue]) -> bool {
        seeds.iter().any(|seed| match seed {
            SeedValue::Account(account) => account == name,
            SeedValue::Data { path, .. } => path == name,
            SeedValue::Bytes(_) | SeedValue::Unsupported(_) => false,
        })
    }

    fn program_seed(&self, seed: &SeedValue, idl: &Idl, named: &str) -> Result<Value, String> {
        match seed {
            SeedValue::Bytes(bytes) if bytes.len() == 32 => Ok(Value::from(bs58::encode(bytes).into_string())),
            SeedValue::Bytes(_) | SeedValue::Account(_) | SeedValue::Data { .. } | SeedValue::Unsupported(_) => Err(
                format!("{named} names its program by a value; state `program` (the IDL program is {})", idl.program),
            ),
        }
    }

    fn seed(&self, seed: &SeedValue, named: &str) -> Result<Value, String> {
        let stated = |name: &str| self.seeds.get(name).ok_or_else(|| format!("{named} needs the seed `{name}`"));

        match seed {
            SeedValue::Bytes(bytes) => Ok(constant_segment(bytes)),
            SeedValue::Account(name) => Ok(segment(stated(name)?, Some("address"))),
            SeedValue::Data { path, field_type } => {
                let encoding = match field_type {
                    FieldType::Option(_) => None,
                    other @ (FieldType::Integer(_)
                    | FieldType::Boolean
                    | FieldType::PublicKey
                    | FieldType::String
                    | FieldType::Utf8Rest
                    | FieldType::Borsh
                    | FieldType::Enum(_)
                    | FieldType::Unsupported(_)) => other.encoding(),
                };
                let value = stated(path)?;

                match (value.is_object(), encoding) {
                    (false, None) => Err(format!("the seed `{path}` of {named} has no encoding; give it as a segment")),
                    (_, encoding) => Ok(segment(value, encoding)),
                }
            }
            SeedValue::Unsupported(refusal) => Err(format!("{named} holds {}", refusal.construct)),
        }
    }
}

/// The IDL of a PDA reference, its name in a finding, and the default address that the IDL gives it.
struct PdaSource<'i> {
    idl: &'i Idl,
    named: String,
    default: Option<&'i AccountDefault>,
}

impl Source<'_> {
    fn default<'i>(&self, idls: &'i Idls) -> Result<PdaSource<'i>, String> {
        match self {
            Source::Account { instruction, account } => {
                let NamedInstruction { idl, instruction: found } = idls.instruction(instruction)?;
                let named = format!("the account `{account}` of `{instruction}`");
                let names = found.accounts.iter().map(|candidate| candidate.name.as_str());
                let near = closest(account, names);
                let found = found.accounts.iter().find(|candidate| candidate.name == *account).ok_or_else(|| {
                    let hint = near.map(|near| format!("; did you mean `{near}`?")).unwrap_or_default();
                    format!("`{instruction}` has no account `{account}`{hint}")
                })?;

                Ok(PdaSource { idl, named, default: found.default.as_ref() })
            }
            Source::Named(reference) => {
                let named = idls.split(reference, "PDA")?;
                let pdas = &named.idl.pdas;
                let found = pdas
                    .iter()
                    .find(|(candidate, _)| candidate == named.item)
                    .ok_or_else(|| named.not_found("PDA", pdas.iter().map(|(candidate, _)| candidate.as_str())))?;

                Ok(PdaSource { idl: named.idl, named: format!("the PDA `{reference}`"), default: Some(&found.1) })
            }
        }
    }
}

/// A seed value as written: a segment object whole, or a text in the seed's encoding.
fn segment(value: &Value, encoding: Option<&str>) -> Value {
    match (value.is_object(), encoding) {
        (false, Some(encoding)) => json!({ "value": value, "encoding": encoding }),
        _ => value.clone(),
    }
}
