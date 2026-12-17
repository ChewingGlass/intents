//! Lowers one IDL instruction and the entry that refines it to the accounts and the data of a
//! static recipe, in the JSON form that the implementation front end reads.
//!
//! An account takes the name of the interface input that binds it, or else its IDL name in
//! lowerCamel. Adjacent constant bytes join into one `hex` segment, as a hand-written recipe holds
//! them.

use serde_json::{json, Map, Value};

use super::idl::{AccountDefault, FieldType, Idl, IdlAccount, IdlInstruction, Refusal, SeedValue};
use super::{camel, Entry, Slot};
use crate::diagnostic::{Code, Diagnostic, Remedy};
use crate::reader::Sink;

/// The associated token program, whose PDA of owner, token program and mint is an `ata`.
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

/// The accounts and the data of one instruction.
pub(super) struct Lowered {
    pub accounts: Vec<Value>,
    pub data: Vec<Value>,
}

/// One part of the data before adjacent constants join.
pub(super) enum Piece {
    Bytes(Vec<u8>),
    Segment(Value),
}

pub(super) struct Lowering<'e, 's> {
    pub idl: &'e Idl,
    pub instruction: &'e IdlInstruction,
    pub entry: &'e Entry,
    pub sink: &'s mut Sink,
    /// The position of the account being lowered. A reference to a later account with a fixed
    /// address takes the address, because an account can name only the accounts before it.
    pub current: usize,
}

impl Lowering<'_, '_> {
    pub fn lower(&mut self) -> Option<Lowered> {
        if let Some(refusal) = &self.instruction.unsupported {
            return self.refused(&self.entry.pointer.clone(), refusal);
        }

        self.check_names();

        let accounts: Option<Vec<Value>> =
            self.instruction.accounts.iter().map(|account| self.account(account)).collect();
        let fields: Option<Vec<Vec<Piece>>> = match self.entry.data_segments.is_empty() {
            true => self
                .instruction
                .data
                .iter()
                .map(|field| self.field(&field.path, &field.field_type, field.constant.as_deref()))
                .collect(),
            false => {
                Some(self.entry.data_segments.iter().map(|segment| vec![Piece::Segment(segment.clone())]).collect())
            }
        };
        let discriminator = self.entry.discriminator.clone().unwrap_or_else(|| self.instruction.discriminator.clone());
        let pieces = std::iter::once(Piece::Bytes(discriminator)).chain(fields?.into_iter().flatten());

        Some(Lowered { accounts: accounts?, data: join_constants(pieces) })
    }

    /// Every account override and every binding names a part of the instruction.
    fn check_names(&mut self) {
        let unknown_accounts: Vec<String> = self
            .entry
            .accounts
            .keys()
            .filter(|name| !self.instruction.accounts.iter().any(|account| &account.name == *name))
            .map(|name| format!("{}/accounts/{name}", self.entry.pointer))
            .collect();
        let unknown_data: Vec<String> = self
            .entry
            .data
            .keys()
            .filter(|path| !self.instruction.data.iter().any(|field| &field.path == *path))
            .map(|path| format!("{}/data/{path}", self.entry.pointer))
            .collect();
        let unknown_slots: Vec<String> = self
            .entry
            .bindings
            .iter()
            .filter(|binding| match &binding.slot {
                Slot::Account(name) => !self.instruction.accounts.iter().any(|account| &account.name == name),
                Slot::Data(path) => !self.instruction.data.iter().any(|field| &field.path == path),
            })
            .map(|binding| format!("{}/inputs/{}", self.entry.pointer, binding.input))
            .collect();

        for pointer in unknown_accounts.iter().chain(&unknown_data).chain(&unknown_slots) {
            let message =
                format!("`{}` names nothing in the IDL instruction `{}`", last(pointer), self.instruction.name);
            let diagnostic = Diagnostic::new(Code::UnresolvedSlot, pointer, message);
            self.sink.push(diagnostic.remedy(Remedy::Json("fix the name, or remove the key")));
        }
    }

    fn account(&mut self, account: &IdlAccount) -> Option<Value> {
        self.current = self.position(&account.name);
        let pointer = format!("{}/accounts/{}", self.entry.pointer, account.name);
        let refined = self.entry.accounts.get(&account.name);
        let field = |key: &str| refined.and_then(|value| value.get(key)).and_then(Value::as_bool);
        let address = match refined.and_then(override_address) {
            Some(address) => address.clone(),
            None => self.default_address(account, &pointer)?,
        };

        let Some(signer) = field("signer").or(account.signer) else {
            return self.refuse(
                Code::NoStaticForm,
                &pointer,
                "either a signer or not".into(),
                Remedy::Json("set \"signer\""),
            );
        };

        let writable = field("writable").unwrap_or(account.writable);
        let flags = [("writable", writable), ("signer", signer)]
            .into_iter()
            .filter(|(_, set)| *set)
            .map(|(flag, _)| (flag.to_owned(), Value::Bool(true)));
        let name = ("name".to_owned(), Value::from(self.account_name(&account.name)));

        // The decompiler writes the flags after an address text, and before an address object.
        let entry: Map<String, Value> = match address.is_string() {
            true => [name, ("address".to_owned(), address)].into_iter().chain(flags).collect(),
            false => std::iter::once(name).chain(flags).chain([("address".to_owned(), address)]).collect(),
        };

        Some(Value::Object(entry))
    }

    fn default_address(&mut self, account: &IdlAccount, pointer: &str) -> Option<Value> {
        if let Some(input) = self.entry.bound(&Slot::Account(account.name.clone())) {
            return Some(Value::from(format!("{{inputs.{input}}}")));
        }

        match &account.default {
            Some(AccountDefault::Address(address)) => Some(Value::from(address.clone())),
            Some(AccountDefault::Account(name)) => self.account_ref(name, pointer),
            Some(AccountDefault::Pda { program, seeds }) => self.pda(program.as_ref(), seeds, pointer),
            Some(AccountDefault::Unsupported(refusal)) => self.refused(pointer, refusal),
            None => self.refuse(
                Code::UnresolvedSlot,
                pointer,
                format!("the account `{}` has no default in the IDL", account.name),
                Remedy::Json("bind it in \"inputs\", or set it in \"accounts\""),
            ),
        }
    }

    fn pda(&mut self, program: Option<&SeedValue>, seeds: &[SeedValue], pointer: &str) -> Option<Value> {
        let program_key = program.map(|seed| match seed {
            SeedValue::Bytes(bytes) => Some(bs58::encode(bytes).into_string()),
            SeedValue::Account(_) | SeedValue::Data { .. } | SeedValue::Unsupported(_) => None,
        });

        if let (Some(Some(key)), [SeedValue::Account(owner), SeedValue::Account(token), SeedValue::Account(mint)]) =
            (&program_key, seeds)
        {
            if key == ATA_PROGRAM {
                let (owner, token, mint) = (
                    self.account_ref(owner, pointer)?,
                    self.account_ref(token, pointer)?,
                    self.account_ref(mint, pointer)?,
                );

                return Some(json!({ "ata": { "owner": owner, "mint": mint, "tokenProgram": token } }));
            }
        }

        let program = match (program, program_key) {
            (None, _) => Value::from(self.idl.program.clone()),
            (Some(_), Some(Some(key))) => Value::from(key),
            (Some(seed), _) => self.seed(seed, pointer)?.get("value")?.clone(),
        };
        let seeds: Option<Vec<Value>> = seeds.iter().map(|seed| self.seed(seed, pointer)).collect();

        Some(json!({ "pda": { "program": program, "seeds": seeds? } }))
    }

    fn seed(&mut self, seed: &SeedValue, pointer: &str) -> Option<Value> {
        match seed {
            SeedValue::Bytes(bytes) => Some(constant_segment(bytes)),
            SeedValue::Account(name) => {
                Some(json!({ "value": self.account_ref(name, pointer)?, "encoding": "address" }))
            }
            SeedValue::Data { path, field_type } => {
                let Some(input) = self.entry.bound(&Slot::Data(path.clone())) else {
                    return self.refuse(
                        Code::UnresolvedSlot,
                        pointer,
                        format!("the seed `{path}` has no input"),
                        Remedy::Json("bind it in \"inputs\""),
                    );
                };

                if let FieldType::Option(_) = field_type {
                    return self.refuse(
                        Code::NoStaticForm,
                        pointer,
                        format!("the optional seed `{path}`"),
                        Remedy::Builder,
                    );
                }

                let encoding = self.encoding(field_type, pointer)?;
                Some(json!({ "value": format!("{{inputs.{input}}}"), "encoding": encoding }))
            }
            SeedValue::Unsupported(refusal) => self.refused(pointer, refusal),
        }
    }

    /// A reference to another account of the instruction: the input that binds it, or its entry.
    fn account_ref(&mut self, name: &str, pointer: &str) -> Option<Value> {
        if let Some(input) = self.entry.bound(&Slot::Account(name.to_owned())) {
            return Some(Value::from(format!("{{inputs.{input}}}")));
        }

        let fixed = self.instruction.accounts.iter().find_map(|account| match &account.default {
            Some(AccountDefault::Address(address)) if account.name == name => Some(address.clone()),
            Some(_) | None => None,
        });

        match (self.instruction.accounts.iter().any(|account| account.name == name), fixed) {
            (true, Some(address)) if self.position(name) > self.current => Some(Value::from(address)),
            (true, _) => Some(Value::from(format!("{{accounts.{}}}", self.account_name(name)))),
            (false, _) => self.refuse(
                Code::UnresolvedSlot,
                pointer,
                format!("`{name}` names no account"),
                Remedy::Tree("fix the IDL"),
            ),
        }
    }

    fn position(&self, name: &str) -> usize {
        self.instruction.accounts.iter().position(|account| account.name == name).unwrap_or(usize::MAX)
    }

    fn account_name(&self, name: &str) -> String {
        self.entry.bound(&Slot::Account(name.to_owned())).map_or_else(|| camel(name), str::to_owned)
    }

    fn field(&mut self, path: &str, field_type: &FieldType, constant: Option<&[u8]>) -> Option<Vec<Piece>> {
        let pointer = format!("{}/data/{path}", self.entry.pointer);

        if let FieldType::Unsupported(refusal) = field_type {
            return self.refused(&pointer, refusal);
        }

        if let Some(value) = self.entry.data.get(path) {
            return match (value.get("kind").and_then(Value::as_str), field_type) {
                (Some("noneValueNode"), FieldType::Option(_)) => Some(vec![Piece::Bytes(vec![0])]),
                (Some(kind), _) => {
                    self.refuse(Code::NoStaticForm, &pointer, format!("`{kind}` here"), Remedy::Json("write a segment"))
                }
                (None, _) => Some(vec![Piece::Segment(value.clone())]),
            };
        }

        if let Some(bytes) = constant {
            return Some(vec![Piece::Bytes(bytes.to_vec())]);
        }

        let Some(input) = self.entry.bound(&Slot::Data(path.to_owned())) else {
            let message = format!("the field `{path}` has no input and no value");
            return self.refuse(
                Code::UnresolvedSlot,
                &pointer,
                message,
                Remedy::Json("bind it in \"inputs\", or set it in \"data\""),
            );
        };

        let value = Value::from(format!("{{inputs.{input}}}"));
        let required = !self.entry.optional_inputs.iter().any(|name| name == input);

        if let (FieldType::Option(inner), true) = (field_type, required) {
            let encoding = self.encoding(inner, &pointer)?;
            return Some(vec![Piece::Bytes(vec![1]), Piece::Segment(json!({ "value": value, "encoding": encoding }))]);
        }

        Some(vec![Piece::Segment(json!({ "value": value, "encoding": self.encoding(field_type, &pointer)? }))])
    }

    fn encoding(&mut self, field_type: &FieldType, pointer: &str) -> Option<&'static str> {
        match (field_type.encoding(), field_type) {
            (Some(encoding), _) => Some(encoding),
            (None, FieldType::Unsupported(refusal)) => self.refused(pointer, refusal),
            (None, other) => self.refuse(Code::NoStaticForm, pointer, format!("{other:?}"), Remedy::Builder),
        }
    }

    fn refuse<T>(&mut self, code: Code, pointer: &str, message: String, remedy: Remedy) -> Option<T> {
        self.sink.push(Diagnostic::new(code, pointer, message).remedy(remedy));

        None
    }

    fn refused<T>(&mut self, pointer: &str, refusal: &Refusal) -> Option<T> {
        let diagnostic = Diagnostic::new(Code::NoStaticForm, pointer, refusal.construct.clone());
        self.sink.push(diagnostic.at_node(refusal.node.clone()).remedy(refusal.remedy));

        None
    }
}

/// The address an account override writes: the value itself, or its `address` key.
fn override_address(value: &Value) -> Option<&Value> {
    let fields_only = value
        .as_object()
        .is_some_and(|object| object.keys().all(|key| ["address", "writable", "signer"].contains(&key.as_str())));

    match fields_only {
        true => value.get("address"),
        false => Some(value),
    }
}

/// The pieces in order, with each run of constant bytes as one `hex` segment.
pub(super) fn join_constants(pieces: impl Iterator<Item = Piece>) -> Vec<Value> {
    let (mut segments, open) = pieces.fold((Vec::new(), Vec::<u8>::new()), |(mut segments, mut open), piece| {
        match piece {
            Piece::Bytes(bytes) => open.extend(bytes),
            Piece::Segment(segment) => {
                if !open.is_empty() {
                    segments.push(hex_segment(&std::mem::take(&mut open)));
                }

                segments.push(segment);
            }
        }

        (segments, open)
    });

    if !open.is_empty() {
        segments.push(hex_segment(&open));
    }

    segments
}

fn hex_segment(bytes: &[u8]) -> Value {
    json!({ "value": bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>(), "encoding": "hex" })
}

/// A constant seed, as `utf8` when its bytes are printable text.
fn constant_segment(bytes: &[u8]) -> Value {
    match std::str::from_utf8(bytes) {
        Ok(text) if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic()) => {
            json!({ "value": text, "encoding": "utf8" })
        }
        _ => hex_segment(bytes),
    }
}

fn last(pointer: &str) -> &str {
    pointer.rsplit('/').next().unwrap_or(pointer)
}
