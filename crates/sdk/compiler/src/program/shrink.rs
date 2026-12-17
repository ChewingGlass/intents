//! Moves an explicit implementation of one instruction to the short form of a program file entry.
//!
//! The entry keeps every key that the IDL cannot state, binds each `{inputs.<name>}` account and
//! data field to its slot, and keeps an account or a data value only where the IDL would resolve
//! another one. The short entry must plan the same instructions as the explicit document
//! ([`super::equivalence`]), or the shrink fails.

use serde_json::{json, Map, Value};

use super::equivalence::planned_instructions;
use super::idl::{Absent, DataField, FieldType, Idl, IdlAccount, IdlInstruction};
use super::{camel, resolve_program, IdlTexts, ProgramText};
use crate::catalog::Catalog;

/// The keys of an explicit document that the program file states, or the IDL replaces.
pub(super) const DROPPED_KEYS: [&str; 4] = ["spec", "kind", "cluster", "recipe"];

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

/// How the flags of a short entry's planned accounts must match the explicit document.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FlagMatch {
    /// Each flag is equal.
    Exact,
    /// A flag that the explicit document sets may stay clear. A call of a composition uses it,
    /// because the table holds the flags of all calls, and the composition merges them again.
    Within,
}

pub fn shrink(document: &Value, target: &ShrinkTarget<'_>, catalog: &Catalog) -> Result<Shrunk, String> {
    shrink_with(document, target, FlagMatch::Exact, catalog)
}

pub fn shrink_with(
    document: &Value,
    target: &ShrinkTarget<'_>,
    flags: FlagMatch,
    catalog: &Catalog,
) -> Result<Shrunk, String> {
    let idl = Idl::parse(target.idl)?;
    let call = single_call(document)?;
    let names: Vec<&str> = call.accounts.iter().filter_map(Value::as_str).collect();
    let written = document.pointer("/recipe/accounts").and_then(Value::as_array).cloned().unwrap_or_default();
    let elsewhere = Elsewhere { table: &written, call: &names };
    let table: Vec<Value> = written.iter().map(|entry| elsewhere.inline(entry, 0)).collect();
    let data = call.data;

    let only = idl.instructions.len() == 1;
    let (instruction, layout) = idl
        .instructions
        .iter()
        .filter(|instruction| only || starts_with_head(instruction, &data))
        .find_map(|instruction| Some((instruction, align(instruction, &names)?)))
        .ok_or("no IDL instruction has this discriminator and account count")?;

    let mut draft = Draft { entry: Map::new(), renames: Vec::new(), flags, program: &idl.program };
    if call.builder {
        draft.entry.insert("builder".into(), Value::from(instruction.name.clone()));
        draft.entry.extend(document.pointer("/recipe/outputs").map(|outputs| ("outputs".to_owned(), outputs.clone())));
    }

    draft.bind_accounts(instruction, &layout, &table);
    draft.remaining_accounts(instruction, &names, &table);
    draft.bind_data(instruction, &data);
    draft.pass_keys(document);
    if !call.builder && draft.entry.get("postConditions") == Some(&json!([{ "invokesOnly": [idl.program] }])) {
        draft.entry.remove("postConditions");
    }

    let trial = |entry: &Map<String, Value>| resolve_one(&instruction.name, entry, target, catalog);
    let plan = |document: &Value| planned_instructions(document, catalog);
    let expected = plan(document);
    draft.override_differing(instruction, &layout, &table, None, None);
    let first = trial(&draft.entry);
    let first_planned = first.as_ref().and_then(plan);
    draft.override_differing(instruction, &layout, &table, expected.as_ref(), first_planned.as_ref());

    let planned = trial(&draft.entry).as_ref().and_then(plan);
    match planned.zip(expected).is_some_and(|(planned, expected)| plans_match(&planned, &expected, flags)) {
        true => Ok(Shrunk { instruction: instruction.name.clone(), entry: Value::Object(draft.entry) }),
        false => Err("the short entry plans other instructions".into()),
    }
}

fn plans_match(planned: &Value, expected: &Value, flags: FlagMatch) -> bool {
    match (flags, planned, expected) {
        (FlagMatch::Within, Value::Object(planned), Value::Object(expected)) if is_flag_pair(planned) => {
            planned.iter().all(|(key, value)| match (value, expected.get(key)) {
                (Value::Bool(false), Some(Value::Bool(_))) => true,
                (value, other) => Some(value) == other,
            }) && planned.len() == expected.len()
        }
        (FlagMatch::Within, Value::Object(planned), Value::Object(expected)) => {
            planned.len() == expected.len()
                && planned
                    .iter()
                    .all(|(key, value)| expected.get(key).is_some_and(|other| plans_match(value, other, flags)))
        }
        (FlagMatch::Within, Value::Array(planned), Value::Array(expected)) => {
            planned.len() == expected.len()
                && planned.iter().zip(expected).all(|(value, other)| plans_match(value, other, flags))
        }
        _ => planned == expected,
    }
}

/// Whether the object is a planned account: an address and its two flags.
fn is_flag_pair(object: &Map<String, Value>) -> bool {
    object.len() == 3 && ["address", "writable", "signer"].iter().all(|key| object.contains_key(*key))
}

/// The accounts and the data of the one instruction that a recipe plans.
struct SingleCall {
    accounts: Vec<Value>,
    data: Vec<Value>,
    /// The recipe is a `program` recipe, which calls a builder program.
    builder: bool,
}

fn single_call(document: &Value) -> Result<SingleCall, String> {
    let recipe = document.get("recipe").ok_or("no recipe")?;
    let list = |value: Option<&Value>| value.and_then(Value::as_array).cloned().unwrap_or_default();
    let calls = recipe.get("instructions").and_then(Value::as_array).map(Vec::as_slice);

    match (recipe.get("kind").and_then(Value::as_str), calls) {
        (Some("static"), Some([call])) => {
            Ok(SingleCall { accounts: list(call.get("accounts")), data: list(call.get("data")), builder: false })
        }
        (Some("program"), _) => {
            let names = list(recipe.get("accounts")).iter().filter_map(|entry| entry.get("name").cloned()).collect();
            Ok(SingleCall { accounts: names, data: list(recipe.get("data")), builder: true })
        }
        _ => Err("not a static recipe of one instruction, nor a program recipe".into()),
    }
}

/// The name that the explicit call gives each IDL account, or `None` for an optional account that
/// the call leaves out. An omitted strategy leaves out the last optional accounts. `None` when the
/// call's accounts do not fit the instruction.
fn align<'n>(instruction: &IdlInstruction, names: &[&'n str]) -> Option<Vec<Option<&'n str>>> {
    let optional: Vec<usize> = (0..instruction.accounts.len())
        .filter(|at| instruction.accounts.get(*at).is_some_and(|account| account.optional))
        .collect();
    let left_out: &[usize] = match (instruction.accounts.len().checked_sub(names.len()), instruction.absent) {
        (Some(0), _) => &[],
        (Some(missing), Absent::Omitted) => optional.get(optional.len().checked_sub(missing)?..)?,
        (None, _) if instruction.remaining.is_some() => &[],
        (Some(_), Absent::ProgramId) | (None, _) => return None,
    };
    let mut present = names.iter();

    Some(
        (0..instruction.accounts.len())
            .map(|at| (!left_out.contains(&at)).then(|| present.next().copied()).flatten())
            .collect(),
    )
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

struct Draft<'p> {
    entry: Map<String, Value>,
    /// Each account's name in the explicit document, and its name in the short form.
    renames: Vec<Rename>,
    flags: FlagMatch,
    /// The IDL's program, which stands in the slot of an absent optional account.
    program: &'p str,
}

struct Rename {
    from: String,
    to: String,
}

impl Draft<'_> {
    fn bind_accounts(&mut self, instruction: &IdlInstruction, layout: &[Option<&str>], table: &[Value]) {
        for (account, name) in instruction.accounts.iter().zip(layout) {
            let Some(name) = name.filter(|name| !self.placeholder(account, table, name)) else {
                self.insert("accounts", &account.name, Value::Null);
                if let Some(name) = name {
                    self.renames.push(Rename { from: (*name).to_owned(), to: camel(&account.name) });
                }
                continue;
            };

            let address = table_entry(table, name).and_then(|entry| entry.get("address"));
            let bound = |input: &str| self.entry.get("inputs").and_then(|inputs| inputs.get(input)).is_some();
            let unbound_input = address.and_then(Value::as_str).and_then(input_name).filter(|input| !bound(input));
            let to = match unbound_input {
                Some(input) => {
                    self.insert("inputs", input, Value::from(format!("accounts.{}", account.name)));
                    input.to_owned()
                }
                None => camel(&account.name),
            };

            self.renames.push(Rename { from: name.to_owned(), to });
        }
    }

    /// Whether the named account is the program's address in the slot of an optional account.
    fn placeholder(&self, account: &IdlAccount, table: &[Value], name: &str) -> bool {
        let address = table_entry(table, name).and_then(|entry| entry.get("address"));

        account.optional && address.and_then(Value::as_str) == Some(self.program)
    }

    /// Writes each account after the IDL's named accounts in `remainingAccounts`, with the flags
    /// that differ from the IDL's remaining accounts.
    fn remaining_accounts(&mut self, instruction: &IdlInstruction, names: &[&str], table: &[Value]) {
        let Some(remaining) = &instruction.remaining else { return };
        let written: Vec<Value> = names
            .iter()
            .skip(instruction.accounts.len())
            .map(|name| {
                let entry = table_entry(table, name).and_then(Value::as_object).cloned().unwrap_or_default();
                let flag = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);
                let address = self.rename(entry.get("address").unwrap_or(&Value::Null));
                let flags = [
                    ("writable", flag("writable"), remaining.writable),
                    ("signer", flag("signer"), remaining.signer == Some(true)),
                ];
                let differing = flags.iter().filter(|(key, written, idl)| {
                    self.wanted(*written, *idl) || (*key == "signer" && remaining.signer.is_none())
                });
                let fields: Map<String, Value> = std::iter::once(("address".to_owned(), address))
                    .chain(differing.map(|(key, written, _)| ((*key).to_owned(), Value::Bool(*written))))
                    .collect();

                match fields.len() {
                    1 => fields.get("address").cloned().unwrap_or_default(),
                    _ => Value::Object(fields),
                }
            })
            .collect();

        if !written.is_empty() {
            self.entry.insert("remainingAccounts".into(), Value::Array(written));
        }
    }

    /// Whether a short entry writes a flag that the explicit document sets to `written`, where the
    /// IDL gives `idl`.
    fn wanted(&self, written: bool, idl: bool) -> bool {
        match self.flags {
            FlagMatch::Exact => written != idl,
            FlagMatch::Within => idl && !written,
        }
    }

    /// Binds each data field after the head. A layout that does not align keeps the data as a list.
    fn bind_data(&mut self, instruction: &IdlInstruction, data: &[Value]) {
        let head_length = instruction.discriminator.len();
        let mut pieces = Pieces::new(data, head_length);
        let fields = pieces.bind(&instruction.data);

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
            FieldValue::Fixed(segment) if segment.get("value") == Some(&Value::from("{builder.bumps}")) => {}
            FieldValue::Fixed(segment) => {
                let renamed = self.rename(&segment);
                self.insert("data", path, renamed);
            }
            FieldValue::Variant(name) => self.insert("data", path, Value::from(name)),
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
        layout: &[Option<&str>],
        table: &[Value],
        expected: Option<&Value>,
        trial_planned: Option<&Value>,
    ) {
        let planned_account = |planned: Option<&Value>, at: usize| {
            planned.and_then(|planned| planned.pointer(&format!("/0/accounts/{at}"))).cloned()
        };

        let present = instruction.accounts.iter().zip(layout).filter_map(|(account, name)| Some((account, (*name)?)));
        for (at, (account, name)) in present.enumerate() {
            if self.entry.get("accounts").and_then(|accounts| accounts.get(&account.name)) == Some(&Value::Null) {
                continue;
            }

            let bound = self.entry.get("inputs").and_then(Value::as_object).is_some_and(|inputs| {
                inputs.values().any(|slot| slot.as_str() == Some(&format!("accounts.{}", account.name)))
            });
            let differs = planned_account(expected, at) != planned_account(trial_planned, at);
            let entry = table_entry(table, name).and_then(Value::as_object).cloned().unwrap_or_default();
            let flag = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);
            let flags = [
                ("writable", flag("writable"), account.writable),
                ("signer", flag("signer"), account.signer == Some(true)),
            ];
            let others =
                entry.iter().filter(|(key, _)| !["name", "address", "writable", "signer"].contains(&key.as_str()));
            let extra: Vec<(String, Value)> = others.map(|(key, value)| (key.clone(), value.clone())).collect();

            if !bound && (differs || account.default.is_none() || !extra.is_empty()) {
                let address = self.rename(entry.get("address").unwrap_or(&Value::Null));
                let differing_flags =
                    flags.iter().filter(|(_, written, idl)| self.wanted(*written, *idl) || account.signer.is_none());
                let fields = std::iter::once(("address".to_owned(), address))
                    .chain(differing_flags.map(|(key, written, _)| ((*key).to_owned(), Value::Bool(*written))))
                    .chain(extra);
                let fields: Map<String, Value> = fields.collect();
                let bare = fields.get("address").filter(|_| fields.len() == 1).cloned();
                self.insert("accounts", &account.name, bare.unwrap_or(Value::Object(fields)));
            } else if bound {
                let differing_flags = flags.iter().filter(|(key, written, idl)| {
                    self.wanted(*written, *idl) || (*key == "signer" && account.signer.is_none())
                });
                let fields: Map<String, Value> =
                    differing_flags.map(|(key, written, _)| ((*key).to_owned(), Value::Bool(*written))).collect();
                if !fields.is_empty() {
                    self.insert("accounts", &account.name, Value::Object(fields));
                }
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

/// The accounts of the table that the call does not take. A reference to one of them inlines its
/// address, because the short entry has no name for it.
struct Elsewhere<'t> {
    table: &'t [Value],
    call: &'t [&'t str],
}

impl Elsewhere<'_> {
    fn inline(&self, value: &Value, depth: u8) -> Value {
        match value {
            Value::String(text) => {
                let name = text.strip_prefix("{accounts.").and_then(|rest| rest.strip_suffix('}'));
                let outside = name.filter(|name| !self.call.contains(name) && depth < 16);
                let address =
                    outside.and_then(|name| table_entry(self.table, name)).and_then(|entry| entry.get("address"));
                match address {
                    Some(address) => self.inline(address, depth.saturating_add(1)),
                    None => value.clone(),
                }
            }
            Value::Array(list) => Value::Array(list.iter().map(|inner| self.inline(inner, depth)).collect()),
            Value::Object(object) => {
                Value::Object(object.iter().map(|(key, inner)| (key.clone(), self.inline(inner, depth))).collect())
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
        }
    }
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

/// What the explicit data writes at one field: an input that binds it, a fixed segment, or the
/// variant of an enum.
enum FieldValue {
    Input(String),
    Fixed(Value),
    Variant(String),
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

    /// The value at each field, in order, and at each field of the variant that an enum's tag names.
    /// `None` when the data does not align with the fields.
    fn bind(&mut self, fields: &[DataField]) -> Option<Vec<BoundField>> {
        let bound = fields.iter().map(|field| {
            let value = self.take(&field.field_type, field.constant.as_deref())?;
            let FieldType::Enum(variants) = &field.field_type else {
                return Some(value.map(|value| BoundField { path: field.path.clone(), value }).into_iter().collect());
            };

            let variant = variants.get(usize::from(*self.take_literal(1)?.first()?))?;
            let chosen = BoundField { path: field.path.clone(), value: FieldValue::Variant(variant.name.clone()) };
            Some(std::iter::once(chosen).chain(self.bind(&variant.fields)?).collect::<Vec<_>>())
        });

        bound.collect::<Option<Vec<Vec<BoundField>>>>().map(|lists| lists.into_iter().flatten().collect())
    }

    /// The value at the next field, `Some(None)` for a constant that the IDL states or an enum, whose
    /// tag [`Self::bind`] reads, or `None` when the data does not align with the field.
    fn take(&mut self, field_type: &FieldType, constant: Option<&[u8]>) -> Option<Option<FieldValue>> {
        if let Some(bytes) = constant {
            return (self.take_literal(bytes.len())? == bytes).then_some(None);
        }

        if let FieldType::Enum(_) = field_type {
            return Some(None);
        }

        if let FieldType::Option(inner) = field_type {
            if self.literal.is_empty() {
                return self.take_reference("borsh").map(Some);
            }

            return match self.take_literal(1)?.as_slice() {
                [0] => Some(Some(FieldValue::Fixed(Value::Null))),
                [1] => self.take_reference(inner.encoding()?).map(Some),
                _ => None,
            };
        }

        let size = fixed_size(field_type);
        match (size, self.literal.is_empty()) {
            (Some(size), false) => {
                let bytes = self.take_literal(size)?;
                Some(Some(FieldValue::Fixed(plain(field_type, &bytes))))
            }
            _ => self.take_reference(field_type.encoding()?).map(Some),
        }
    }

    fn take_literal(&mut self, size: usize) -> Option<Vec<u8>> {
        (self.literal.len() >= size).then(|| self.literal.drain(..size).collect())
    }

    fn take_reference(&mut self, encoding: &str) -> Option<FieldValue> {
        if self.literal.is_empty() && self.rest.first()?.get("read").is_some() {
            return Some(FieldValue::Fixed(self.rest.remove(0)));
        }

        let written = self.rest.first()?.get("encoding")?.as_str()?;
        if !self.literal.is_empty() || (written != encoding && written != "borsh") {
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

/// The literal bytes of a fixed-size field as a plain JSON value: a number, a `bool` or an address.
fn plain(field_type: &FieldType, bytes: &[u8]) -> Value {
    let negative = bytes.last().is_some_and(|byte| byte & 0x80 != 0);
    let mut wide = [if negative { 0xff } else { 0 }; 16];
    wide.iter_mut().zip(bytes).for_each(|(slot, byte)| *slot = *byte);

    match (field_type, bytes) {
        (FieldType::Boolean, [flag @ (0 | 1)]) => Value::Bool(*flag == 1),
        (FieldType::PublicKey, _) => Value::from(bs58::encode(bytes).into_string()),
        (FieldType::Integer(encoding), _) if encoding.starts_with('i') => {
            let value = i128::from_le_bytes(wide);
            i64::try_from(value).map_or_else(|_| Value::from(value.to_string()), Value::from)
        }
        (FieldType::Integer(_), _) => {
            wide.iter_mut().skip(bytes.len()).for_each(|slot| *slot = 0);
            let value = u128::from_le_bytes(wide);
            u64::try_from(value).map_or_else(|_| Value::from(value.to_string()), Value::from)
        }
        _ => json!({ "value": bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>(), "encoding": "hex" }),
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
        FieldType::String
        | FieldType::Utf8Rest
        | FieldType::Option(_)
        | FieldType::Borsh
        | FieldType::Enum(_)
        | FieldType::Unsupported(_) => None,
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
        "instructions": if entry.contains_key("builder") { json!({}) } else { json!({ instruction: entry }) },
        "implementations": if entry.contains_key("builder") { json!({ instruction: entry }) } else { json!({}) },
    });
    let text = program.to_string();
    let resolved = resolve_program(ProgramText { text: &text, path: None }, &IdlTexts::main(Some(target.idl)), catalog);

    resolved.ok().and_then(|documents| documents.into_iter().last()).map(|document| document.value)
}
