//! A composition: an `implementations` entry whose `instructions` list calls several IDL
//! instructions in one transaction (design section 5A.2).
//!
//! Each call names its IDL instruction by `name`, and by `idl` when it is not of the main IDL. An
//! input binds `instructions.<label>.accounts.<name>` or `instructions.<label>.data.<path>`. An
//! account override can name another call's account as `instructions.<label>.accounts.<name>`.
//!
//! Each call lowers on its own. The account table then holds each account once: two accounts with
//! the same derivation are one entry, with the flags of every use. A derivation inside an address
//! that equals an earlier entry names that entry.

use serde_json::{json, Map, Value};

use super::idls::Idls;
use super::lower::{account_entry, Flags, Lowering};
use super::{Binding, Entry};
use crate::diagnostic::{Code, Diagnostic, Remedy};
use crate::reader::Sink;

/// The deepest chain of references that an address may hold.
const MAX_DEPTH: u8 = 16;

/// One call of a composition.
pub(crate) struct Call {
    pub label: String,
    /// The `idls` name of the IDL, or `None` for the main IDL.
    pub idl: Option<String>,
    pub entry: Entry,
}

/// The calls of a composition entry, each with the bindings of its label. An entry with no
/// `instructions` has none.
pub(super) fn calls(
    raw: &Map<String, Value>,
    pointer: &str,
    bindings: &[Binding],
    optional_inputs: &[String],
    sink: &mut Sink,
) -> Option<Vec<Call>> {
    let Some(list) = raw.get("instructions") else { return Some(Vec::new()) };
    let Some(list) = list.as_array() else {
        sink.push(Diagnostic::new(Code::WrongType, &format!("{pointer}/instructions"), "expected a list"));
        return None;
    };

    list.iter()
        .enumerate()
        .map(|(at, call)| read_call(call, &format!("{pointer}/instructions/{at}"), bindings, optional_inputs, sink))
        .collect()
}

fn read_call(
    call: &Value,
    pointer: &str,
    bindings: &[Binding],
    optional_inputs: &[String],
    sink: &mut Sink,
) -> Option<Call> {
    let text = |key: &str| call.get(key).and_then(Value::as_str);
    let (Some(label), Some(name)) = (text("label"), text("name")) else {
        sink.push(Diagnostic::new(Code::MissingKey, pointer, "a call needs a `label` and a `name`"));
        return None;
    };

    let object = |key: &str| call.get(key).and_then(Value::as_object).cloned().unwrap_or_default();
    let own = bindings.iter().filter(|binding| binding.label.as_deref() == Some(label));
    let entry = Entry {
        pointer: pointer.to_owned(),
        bindings: own.map(|binding| Binding { label: None, ..binding.clone() }).collect(),
        optional_inputs: optional_inputs.to_vec(),
        accounts: object("accounts"),
        remaining_accounts: call.get("remainingAccounts").and_then(Value::as_array).cloned().unwrap_or_default(),
        data: object("data"),
        data_segments: call.get("data").and_then(Value::as_array).cloned().unwrap_or_default(),
        ..Entry::empty(name)
    };

    Some(Call { label: label.to_owned(), idl: text("idl").map(str::to_owned), entry })
}

/// A call after its lowering, with each account's IDL name beside its lowered entry.
struct LoweredCall {
    label: String,
    program: String,
    idl_names: Vec<String>,
    accounts: Vec<Value>,
    data: Vec<Value>,
}

/// One entry of the merged account table.
struct TableEntry {
    name: String,
    address: Value,
    writable: bool,
    signer: bool,
    others: Map<String, Value>,
}

/// The static recipe of the calls, or `None` with findings.
pub(super) fn recipe(calls: &[Call], idls: &Idls, sink: &mut Sink) -> Option<Value> {
    let lowered: Option<Vec<LoweredCall>> = calls.iter().map(|call| lower_call(call, idls, sink)).collect();
    let lowered = lowered?;
    let merged = Merge { calls: &lowered }.table(sink)?;

    let instructions: Vec<Value> = lowered
        .iter()
        .enumerate()
        .map(|(at, call)| {
            let names = merged.names.get(at).cloned().unwrap_or_default();
            json!({ "program": call.program, "accounts": names, "data": call.data })
        })
        .collect();
    let accounts: Vec<Value> = merged.table.iter().map(|entry| entry.value(&merged.table)).collect();

    Some(json!({ "kind": "static", "accounts": accounts, "instructions": instructions }))
}

fn lower_call(call: &Call, idls: &Idls, sink: &mut Sink) -> Option<LoweredCall> {
    let idl = match &call.idl {
        Some(name) => idls.named(name),
        None => idls.main(),
    };
    let Some(idl) = idl else {
        let diagnostic = Diagnostic::new(Code::UnresolvedSlot, &format!("{}/idl", call.entry.pointer), "no such IDL");
        sink.push(diagnostic.remedy(Remedy::Json("name an IDL of \"idls\", or add the main \"idl\"")));
        return None;
    };

    let Some(instruction) = idl.instruction(&call.entry.instruction) else {
        let message = format!("the IDL has no instruction `{}`", call.entry.instruction);
        let diagnostic = Diagnostic::new(Code::UnresolvedSlot, &format!("{}/name", call.entry.pointer), message);
        sink.push(diagnostic.remedy(Remedy::Json("fix the name")));
        return None;
    };

    let lowered = Lowering { idl, instruction, entry: &call.entry, sink, current: 0 }.lower()?;

    Some(LoweredCall {
        label: call.label.clone(),
        program: idl.program.clone(),
        idl_names: instruction.accounts.iter().map(|account| account.name.clone()).collect(),
        accounts: lowered.accounts,
        data: lowered.data,
    })
}

/// The merged table, and each call's account names in it.
struct Merged {
    table: Vec<TableEntry>,
    names: Vec<Vec<String>>,
}

struct Merge<'c> {
    calls: &'c [LoweredCall],
}

impl Merge<'_> {
    fn table(&self, sink: &mut Sink) -> Option<Merged> {
        let mut table: Vec<TableEntry> = Vec::new();
        let mut names = Vec::new();

        for (at, call) in self.calls.iter().enumerate() {
            let mut call_names = Vec::new();
            for account in &call.accounts {
                let address = self.inline(at, account.get("address").unwrap_or(&Value::Null), 0, sink)?;
                let flag = |key: &str| account.get(key).and_then(Value::as_bool).unwrap_or(false);
                let others = account
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(key, _)| !["name", "address", "writable", "signer"].contains(&key.as_str()))
                    .map(|(key, value)| (key.clone(), value.clone()));

                match table.iter_mut().find(|entry| entry.address == address) {
                    Some(entry) => {
                        entry.writable |= flag("writable");
                        entry.signer |= flag("signer");
                        entry.others.extend(others);
                        call_names.push(entry.name.clone());
                    }
                    None => {
                        let name = unique_name(&table, account, &call.label);
                        call_names.push(name.clone());
                        table.push(TableEntry {
                            name,
                            address,
                            writable: flag("writable"),
                            signer: flag("signer"),
                            others: others.collect(),
                        });
                    }
                }
            }

            names.push(call_names);
        }

        Some(Merged { table: in_reference_order(table), names })
    }

    /// The value with every account reference replaced by the address that it names.
    fn inline(&self, call: usize, value: &Value, depth: u8, sink: &mut Sink) -> Option<Value> {
        if depth > MAX_DEPTH {
            sink.push(Diagnostic::new(Code::InvalidValue, "", "the account references form a cycle"));
            return None;
        }

        match value {
            Value::String(text) => match self.target(call, text) {
                Some((target, address)) => self.inline(target, &address, depth.saturating_add(1), sink),
                None => Some(value.clone()),
            },
            Value::Array(list) => list.iter().map(|inner| self.inline(call, inner, depth, sink)).collect(),
            Value::Object(object) => object
                .iter()
                .map(|(key, inner)| Some((key.clone(), self.inline(call, inner, depth, sink)?)))
                .collect::<Option<Map<String, Value>>>()
                .map(Value::Object),
            Value::Null | Value::Bool(_) | Value::Number(_) => Some(value.clone()),
        }
    }

    /// The call and the address that a reference names: `{accounts.<name>}` of the same call, or
    /// `instructions.<label>.accounts.<IDL name>` of another call.
    fn target(&self, call: usize, text: &str) -> Option<(usize, Value)> {
        let own = text.strip_prefix("{accounts.").and_then(|rest| rest.strip_suffix('}'));
        if let Some(name) = own {
            let accounts = &self.calls.get(call)?.accounts;
            let account = accounts.iter().find(|account| account.get("name").and_then(Value::as_str) == Some(name))?;
            return Some((call, account.get("address")?.clone()));
        }

        let (label, name) = text.strip_prefix("instructions.")?.split_once(".accounts.")?;
        let target = self.calls.iter().position(|other| other.label == label)?;
        let other = self.calls.get(target)?;
        let position = other.idl_names.iter().position(|idl_name| idl_name == name)?;

        Some((target, other.accounts.get(position)?.get("address")?.clone()))
    }
}

/// The account's lowered name, or the call's label before it when an earlier entry has that name.
fn unique_name(table: &[TableEntry], account: &Value, label: &str) -> String {
    let name = account.get("name").and_then(Value::as_str).unwrap_or_default();
    let taken = |candidate: &str| table.iter().any(|entry| entry.name == candidate);

    match taken(name) {
        false => name.to_owned(),
        true => {
            let capitalized: String =
                name.chars().take(1).flat_map(char::to_uppercase).chain(name.chars().skip(1)).collect();
            format!("{label}{capitalized}")
        }
    }
}

impl TableEntry {
    /// The table entry, with each derivation inside its address that equals an earlier entry's
    /// address written as a reference to that entry.
    fn value(&self, table: &[TableEntry]) -> Value {
        let earlier: Vec<&TableEntry> = table.iter().take_while(|entry| entry.name != self.name).collect();
        let address = match &self.address {
            Value::Object(object) => {
                Value::Object(object.iter().map(|(key, inner)| (key.clone(), referenced(inner, &earlier))).collect())
            }
            other @ (Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_)) => {
                other.clone()
            }
        };

        account_entry(&self.name, address, Flags { writable: self.writable, signer: self.signer }, self.others.clone())
    }
}

/// `value` with each derivation, and each account that a `read` names, that an earlier entry
/// holds as `{accounts.<name>}`.
fn referenced(value: &Value, earlier: &[&TableEntry]) -> Value {
    referenced_at(value, None, earlier)
}

fn referenced_at(value: &Value, key: Option<&str>, earlier: &[&TableEntry]) -> Value {
    if names_an_account(value, key) {
        if let Some(entry) = earlier.iter().find(|entry| &entry.address == value) {
            return Value::from(format!("{{accounts.{}}}", entry.name));
        }
    }

    match value {
        Value::Object(object) => Value::Object(
            object.iter().map(|(key, inner)| (key.clone(), referenced_at(inner, Some(key), earlier))).collect(),
        ),
        Value::Array(list) => Value::Array(list.iter().map(|inner| referenced_at(inner, None, earlier)).collect()),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => value.clone(),
    }
}

/// Whether a value inside an address must name a table entry: a derivation, or the account of a
/// `read`.
fn names_an_account(value: &Value, key: Option<&str>) -> bool {
    value.is_object() || (value.is_string() && key == Some("account"))
}

/// Whether `value` holds `address` below its top, where [`referenced`] writes a reference.
fn holds(value: &Value, address: &Value) -> bool {
    let inner =
        |inner: &Value, key: Option<&str>| (names_an_account(inner, key) && inner == address) || holds(inner, address);

    match value {
        Value::Object(object) => object.iter().any(|(key, value)| inner(value, Some(key))),
        Value::Array(list) => list.iter().any(|value| inner(value, None)),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => false,
    }
}

/// The table with each entry after the entries that its address names, and otherwise in order.
fn in_reference_order(mut pending: Vec<TableEntry>) -> Vec<TableEntry> {
    let mut placed = Vec::with_capacity(pending.len());
    while !pending.is_empty() {
        let ready = |entry: &TableEntry| {
            !pending.iter().any(|other| other.name != entry.name && holds(&entry.address, &other.address))
        };
        let at = pending.iter().position(ready).unwrap_or(0);
        placed.push(pending.remove(at));
    }

    placed
}
