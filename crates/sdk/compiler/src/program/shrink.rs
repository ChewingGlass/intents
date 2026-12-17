//! Moves an explicit implementation of one instruction to the short form of a program file entry.
//!
//! The entry keeps every key that the IDL cannot state, binds each `{inputs.<name>}` account and
//! data field to its slot, and keeps an account or a data value only where the IDL would resolve
//! another one. The short entry must plan the same instructions as the explicit document
//! ([`super::equivalence`]), or the shrink fails.

use serde_json::{json, Map, Value};

use super::equivalence::planned_instructions;
use super::idl::{AccountDefault, FieldType, Idl, IdlInstruction};
use super::{camel, resolve_program, ProgramText};
use crate::catalog::Catalog;

/// The keys of an explicit document that the program file states, or the IDL replaces.
const DROPPED_KEYS: [&str; 4] = ["spec", "kind", "cluster", "recipe"];

/// The short entry, and the IDL name of the instruction that it calls.
pub struct Shrunk {
    pub instruction: String,
    pub entry: Value,
}

/// The program file settings that the trial resolution of a short entry needs.
pub struct ShrinkTarget<'t> {
    pub idl: &'t str,
    pub organization: &'t str,
    pub program_name: &'t str,
}

pub fn shrink(document: &Value, target: &ShrinkTarget<'_>, catalog: &Catalog) -> Result<Shrunk, String> {
    let idl = Idl::parse(target.idl)?;
    let call = single_call(document)?;
    let table = document.pointer("/recipe/accounts").and_then(Value::as_array).cloned().unwrap_or_default();
    let names: Vec<&str> =
        call.get("accounts").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let data: Vec<Value> = call.get("data").and_then(Value::as_array).cloned().unwrap_or_default();

    if table.iter().any(|entry| !names.contains(&entry.get("name").and_then(Value::as_str).unwrap_or_default())) {
        return Err("the recipe holds an account that the instruction does not take".into());
    }

    let instruction = idl
        .instructions
        .iter()
        .find(|instruction| instruction.accounts.len() == names.len() && starts_with_head(instruction, &data))
        .ok_or("no IDL instruction has this discriminator and account count")?;

    let mut draft = Draft { entry: Map::new(), renames: Vec::new() };
    draft.bind_accounts(instruction, &names, &table);
    draft.bind_data(instruction, &data);
    draft.pass_keys(document);

    let trial = |entry: &Map<String, Value>| resolve_one(&instruction.name, entry, target, catalog);
    let plan = |document: &Value| planned_instructions(document, catalog);
    let expected = plan(document);
    let first = trial(&draft.entry);
    let first_planned = first.as_ref().and_then(plan);
    draft.override_differing(instruction, &names, &table, expected.as_ref(), first_planned.as_ref());

    match trial(&draft.entry).as_ref().and_then(plan) == expected {
        true => Ok(Shrunk { instruction: instruction.name.clone(), entry: Value::Object(draft.entry) }),
        false => Err("the short entry plans other instructions".into()),
    }
}

fn single_call(document: &Value) -> Result<&Value, String> {
    let kind = document.pointer("/recipe/kind").and_then(Value::as_str);
    let calls = document.pointer("/recipe/instructions").and_then(Value::as_array).map(Vec::as_slice);

    match (kind, calls) {
        (Some("static"), Some([call])) => Ok(call),
        _ => Err("not a static recipe of one instruction".into()),
    }
}

/// Whether the data starts with the instruction's discriminator and its leading constant fields.
fn starts_with_head(instruction: &IdlInstruction, data: &[Value]) -> bool {
    let leading_constants = instruction.data.iter().map_while(|field| field.constant.as_deref()).flatten();
    let head: Vec<u8> = instruction.discriminator.iter().chain(leading_constants).copied().collect();

    !head.is_empty() && leading_literal(data).starts_with(&head)
}

fn leading_literal(data: &[Value]) -> Vec<u8> {
    data.iter().map_while(literal_bytes).flatten().collect()
}

fn literal_bytes(segment: &Value) -> Option<Vec<u8>> {
    let value = segment.get("value")?.as_str().filter(|value| !value.starts_with('{'))?;

    match segment.get("encoding")?.as_str()? {
        "hex" => super::idl::hex(value),
        "utf8" => Some(value.as_bytes().to_vec()),
        _ => None,
    }
}

struct Draft {
    entry: Map<String, Value>,
    /// Each account's name in the explicit document, and its name in the short form.
    renames: Vec<Rename>,
}

struct Rename {
    from: String,
    to: String,
}

impl Draft {
    fn bind_accounts(&mut self, instruction: &IdlInstruction, names: &[&str], table: &[Value]) {
        for (account, name) in instruction.accounts.iter().zip(names) {
            let address = table_entry(table, name).and_then(|entry| entry.get("address"));
            let to = match address.and_then(Value::as_str).and_then(input_name) {
                Some(input) => {
                    self.insert("inputs", input, Value::from(format!("accounts.{}", account.name)));
                    input.to_owned()
                }
                None => camel(&account.name),
            };

            self.renames.push(Rename { from: (*name).to_owned(), to });
        }
    }

    /// Binds each data field after the head. A layout that does not align keeps the data as a list.
    fn bind_data(&mut self, instruction: &IdlInstruction, data: &[Value]) {
        let head_length = instruction.discriminator.len();
        let mut pieces = Pieces::new(data, head_length);
        let fields: Option<Vec<BoundField>> = instruction
            .data
            .iter()
            .filter_map(|field| match pieces.take(&field.field_type, field.constant.as_deref()) {
                Some(Some(value)) => Some(Some(BoundField { path: field.path.clone(), value })),
                Some(None) => None,
                None => Some(None),
            })
            .collect();

        match fields.filter(|_| pieces.is_empty()) {
            Some(fields) => fields.into_iter().for_each(|field| self.bind_field(&field.path, field.value)),
            None => {
                let rest = Pieces::new(data, head_length).rest();
                let renamed = rest.iter().map(|segment| self.rename(segment)).collect();
                self.entry.insert("data".into(), Value::Array(renamed));
            }
        }
    }

    fn bind_field(&mut self, path: &str, value: FieldValue) {
        match value {
            FieldValue::Input(input) => self.insert("inputs", &input, Value::from(format!("data.{path}"))),
            FieldValue::Fixed(segment) => self.insert("data", path, segment),
        }
    }

    fn pass_keys(&mut self, document: &Value) {
        let passed =
            document.as_object().into_iter().flatten().filter(|(key, _)| !DROPPED_KEYS.contains(&key.as_str()));
        let renamed: Vec<(String, Value)> = passed.map(|(key, value)| (key.clone(), self.rename(value))).collect();
        self.entry.extend(renamed);
    }

    /// Adds an override for each account that the trial resolved to another address or role.
    fn override_differing(
        &mut self,
        instruction: &IdlInstruction,
        names: &[&str],
        table: &[Value],
        expected: Option<&Value>,
        trial_planned: Option<&Value>,
    ) {
        let planned_account = |planned: Option<&Value>, at: usize| {
            planned.and_then(|planned| planned.pointer(&format!("/0/accounts/{at}"))).cloned()
        };

        for (at, (account, name)) in instruction.accounts.iter().zip(names).enumerate() {
            let bound = self.entry.get("inputs").and_then(Value::as_object).is_some_and(|inputs| {
                inputs.values().any(|slot| slot.as_str() == Some(&format!("accounts.{}", account.name)))
            });
            let differs = planned_account(expected, at) != planned_account(trial_planned, at);
            let entry = table_entry(table, name).cloned().unwrap_or_default();

            if !bound && (differs || account.default.is_none()) {
                let address = fixed_inlined(&self.rename(entry.get("address").unwrap_or(&Value::Null)), instruction);
                let flag = |key: &str| Value::Bool(entry.get(key).and_then(Value::as_bool).unwrap_or(false));
                let fields = json!({ "address": address, "writable": flag("writable"), "signer": flag("signer") });
                self.insert("accounts", &account.name, fields);
            }
        }
    }

    fn insert(&mut self, map: &str, key: &str, value: Value) {
        let object = self.entry.entry(map).or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(object) = object {
            object.insert(key.to_owned(), value);
        }
    }

    /// The value with each `{accounts.<from>}` reference named as the short form names it.
    fn rename(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::from(self.renames.iter().fold(text.clone(), |text, rename| {
                text.replace(&format!("{{accounts.{}}}", rename.from), &format!("{{accounts.{}}}", rename.to))
                    .replace(&format!("{{accounts.{}.", rename.from), &format!("{{accounts.{}.", rename.to))
            })),
            Value::Array(list) => Value::Array(list.iter().map(|inner| self.rename(inner)).collect()),
            Value::Object(object) => {
                Value::Object(object.iter().map(|(key, inner)| (key.clone(), self.rename(inner))).collect())
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
        }
    }
}

/// The value with each reference to an account of a fixed address as that address, so an override
/// never names an account that comes later in the table.
fn fixed_inlined(value: &Value, instruction: &IdlInstruction) -> Value {
    let fixed = instruction.accounts.iter().filter_map(|account| match &account.default {
        Some(AccountDefault::Address(address)) => Some((format!("{{accounts.{}}}", camel(&account.name)), address)),
        Some(_) | None => None,
    });
    let text = value.to_string();
    let inlined = fixed
        .fold(text, |text, (reference, address)| text.replace(&format!("\"{reference}\""), &format!("\"{address}\"")));

    serde_json::from_str(&inlined).unwrap_or_else(|_| value.clone())
}

fn table_entry<'t>(table: &'t [Value], name: &str) -> Option<&'t Value> {
    table.iter().find(|entry| entry.get("name").and_then(Value::as_str) == Some(name))
}

/// `X` of a value that is exactly `{inputs.X}`.
fn input_name(text: &str) -> Option<&str> {
    text.strip_prefix("{inputs.")?.strip_suffix('}').filter(|name| !name.contains(['.', '}']))
}

struct BoundField {
    path: String,
    value: FieldValue,
}

/// What the explicit data writes at one field: an input that binds it, or a fixed segment.
enum FieldValue {
    Input(String),
    Fixed(Value),
}

/// The explicit data after the head, as literal bytes and reference segments.
struct Pieces {
    literal: Vec<u8>,
    rest: Vec<Value>,
}

impl Pieces {
    fn new(data: &[Value], skip: usize) -> Self {
        let literal_count = data.iter().take_while(|segment| literal_bytes(segment).is_some()).count();
        let literal = leading_literal(data).into_iter().skip(skip).collect();

        Self { literal, rest: data.iter().skip(literal_count).cloned().collect() }
    }

    fn is_empty(&self) -> bool {
        self.literal.is_empty() && self.rest.is_empty()
    }

    /// The data as a list of segments.
    fn rest(self) -> Vec<Value> {
        let literal = (!self.literal.is_empty()).then(|| {
            json!({ "value": self.literal.iter().map(|byte| format!("{byte:02x}")).collect::<String>(), "encoding": "hex" })
        });

        literal.into_iter().chain(self.rest).collect()
    }

    /// The value at the next field, `Some(None)` for a constant that the IDL states, or `None` when the
    /// data does not align with the field.
    fn take(&mut self, field_type: &FieldType, constant: Option<&[u8]>) -> Option<Option<FieldValue>> {
        if let Some(bytes) = constant {
            return (self.take_literal(bytes.len())? == bytes).then_some(None);
        }

        if let FieldType::Option(inner) = field_type {
            return match self.take_literal(1)?.as_slice() {
                [0] => Some(Some(FieldValue::Fixed(json!({ "kind": "noneValueNode" })))),
                [1] => self.take_reference(inner.encoding()?).map(Some),
                _ => None,
            };
        }

        let size = fixed_size(field_type);
        match (size, self.literal.is_empty()) {
            (Some(size), false) => {
                let bytes = self.take_literal(size)?;
                let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
                Some(Some(FieldValue::Fixed(json!({ "value": hex, "encoding": "hex" }))))
            }
            _ => self.take_reference(field_type.encoding()?).map(Some),
        }
    }

    fn take_literal(&mut self, size: usize) -> Option<Vec<u8>> {
        (self.literal.len() >= size).then(|| self.literal.drain(..size).collect())
    }

    fn take_reference(&mut self, encoding: &str) -> Option<FieldValue> {
        if !self.literal.is_empty() || self.rest.first()?.get("encoding")?.as_str()? != encoding {
            return None;
        }

        let segment = self.rest.remove(0);
        let following = self.rest.iter().take_while(|segment| literal_bytes(segment).is_some()).count();
        self.literal = self.rest.drain(..following).filter_map(|segment| literal_bytes(&segment)).flatten().collect();

        match segment.get("value").and_then(Value::as_str).and_then(input_name) {
            Some(input) => Some(FieldValue::Input(input.to_owned())),
            None => Some(FieldValue::Fixed(segment)),
        }
    }
}

fn fixed_size(field_type: &FieldType) -> Option<usize> {
    match field_type {
        FieldType::Integer(encoding) => match encoding.trim_start_matches(['u', 'i']).trim_end_matches("le") {
            "8" => Some(1),
            "16" => Some(2),
            "32" => Some(4),
            "64" => Some(8),
            "128" => Some(16),
            _ => None,
        },
        FieldType::Boolean => Some(1),
        FieldType::PublicKey => Some(32),
        FieldType::String | FieldType::Option(_) | FieldType::Unsupported(_) => None,
    }
}

/// The implementation that one short entry resolves to, or `None` when it does not resolve.
fn resolve_one(
    instruction: &str,
    entry: &Map<String, Value>,
    target: &ShrinkTarget<'_>,
    catalog: &Catalog,
) -> Option<Value> {
    let program = json!({
        "organization": target.organization,
        "programName": target.program_name,
        "cluster": "mainnet",
        "instructions": { instruction: entry },
    });
    let text = program.to_string();
    let resolved = resolve_program(ProgramText { text: &text, path: None }, Some(target.idl), catalog);

    resolved.ok().and_then(|documents| documents.into_iter().last()).map(|document| document.value)
}
