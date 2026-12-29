//! An address that names the PDA of an IDL instruction account, so that an entry states only the
//! values of its seeds:
//!
//! ```json
//! { "pda": { "idl": "whirlpool", "instruction": "increase_liquidity", "account": "position",
//!            "seeds": { "position_mint": "{inputs.position}" } } }
//! ```
//!
//! The resolver writes the `pda` that a hand-written recipe holds: the program, then each seed in the
//! order of the IDL. A constant seed takes its bytes from the IDL. A seed that names an account or an
//! argument of the instruction takes its value from `seeds`, as a text in the seed's encoding or as a
//! segment object that replaces it. `idl` names an IDL of `idls`, or the main IDL when it is absent.
//! `program` replaces the program that the IDL derives the address under.
//!
//! The expansion runs on the entry before it lowers, so every recipe form can name such a PDA.

use serde_json::{json, Map, Value};

use super::idl::{AccountDefault, FieldType, Idl, SeedValue};
use super::idls::Idls;
use super::include::RawEntry;
use super::lower::constant_segment;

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
            .map(|(key, inner)| match (key.as_str(), inner.get("instruction")) {
                ("pda", Some(_)) => Ok((key.clone(), Reference::read(inner)?.pda(idls)?)),
                _ => Ok((key.clone(), expand(inner, idls)?)),
            })
            .collect::<Result<Map<String, Value>, String>>()
            .map(Value::Object),
        Value::Array(list) => list.iter().map(|inner| expand(inner, idls)).collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Ok(value.clone()),
    }
}

/// A `pda` that names an IDL instruction account.
struct Reference<'v> {
    idl: Option<&'v str>,
    instruction: &'v str,
    account: &'v str,
    seeds: Map<String, Value>,
    program: Option<&'v Value>,
}

impl<'v> Reference<'v> {
    fn read(value: &'v Value) -> Result<Self, String> {
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        let known = ["idl", "instruction", "account", "seeds", "program"];

        if let Some(key) =
            value.as_object().into_iter().flatten().map(|(key, _)| key).find(|key| !known.contains(&key.as_str()))
        {
            return Err(format!("a PDA reference has no key `{key}`"));
        }

        Ok(Self {
            idl: text("idl"),
            instruction: text("instruction").ok_or("a PDA reference names its `instruction`")?,
            account: text("account").ok_or("a PDA reference names its `account`")?,
            seeds: value.get("seeds").and_then(Value::as_object).cloned().unwrap_or_default(),
            program: value.get("program"),
        })
    }

    fn pda(&self, idls: &Idls) -> Result<Value, String> {
        let idl = match self.idl {
            Some(name) => idls.named(name).ok_or_else(|| format!("the program file has no IDL `{name}`"))?,
            None => idls.main().ok_or("the program file has no main IDL")?,
        };
        let named = format!("`{}.{}`", self.instruction, self.account);
        let instruction = idl
            .instruction(self.instruction)
            .ok_or_else(|| format!("the IDL has no instruction `{}`", self.instruction))?;
        let account = instruction
            .accounts
            .iter()
            .find(|account| account.name == self.account)
            .ok_or_else(|| format!("the IDL has no account {named}"))?;
        let Some(AccountDefault::Pda { program, seeds }) = &account.default else {
            return Err(format!("the IDL gives the account {named} no PDA"));
        };

        let program = match (self.program, program) {
            (Some(stated), _) => stated.clone(),
            (None, None) => Value::from(idl.program.clone()),
            (None, Some(seed)) => self.program_seed(seed, idl, &named)?,
        };
        let seeds = seeds.iter().map(|seed| self.seed(seed, &named)).collect::<Result<Vec<Value>, String>>()?;
        let unused = self.seeds.keys().find(|name| !self.names_a_seed(name, account_seeds(&account.default)));

        match unused {
            Some(name) => Err(format!("the PDA of {named} has no seed `{name}`")),
            None => Ok(json!({ "program": program, "seeds": seeds })),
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
            SeedValue::Bytes(_) | SeedValue::Account(_) | SeedValue::Data { .. } | SeedValue::Unsupported(_) => {
                Err(format!(
                    "the PDA of {named} names its program by a value; state `program` (the IDL program is {})",
                    idl.program
                ))
            }
        }
    }

    fn seed(&self, seed: &SeedValue, named: &str) -> Result<Value, String> {
        let stated =
            |name: &str| self.seeds.get(name).ok_or_else(|| format!("the PDA of {named} needs the seed `{name}`"));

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
            SeedValue::Unsupported(refusal) => Err(format!("the PDA of {named} holds {}", refusal.construct)),
        }
    }
}

fn account_seeds(default: &Option<AccountDefault>) -> &[SeedValue] {
    match default {
        Some(AccountDefault::Pda { seeds, .. }) => seeds,
        Some(AccountDefault::Address(_) | AccountDefault::Account(_) | AccountDefault::Unsupported(_)) | None => &[],
    }
}

/// A seed value as written: a segment object whole, or a text in the seed's encoding.
fn segment(value: &Value, encoding: Option<&str>) -> Value {
    match (value.is_object(), encoding) {
        (false, Some(encoding)) => json!({ "value": value, "encoding": encoding }),
        _ => value.clone(),
    }
}
