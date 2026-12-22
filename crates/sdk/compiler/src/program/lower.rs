//! Lowers one IDL instruction and the entry that refines it to the accounts and the data of a
//! static recipe, in the JSON form that the implementation front end reads.
//!
//! An account takes the name of the interface input that binds it, or else its IDL name in
//! lowerCamel. Adjacent constant bytes join into one `hex` segment, as a hand-written recipe holds
//! them.

use serde_json::{json, Map, Value};

use super::idl::{
    Absent, AccountDefault, DataField, FieldType, Idl, IdlAccount, IdlInstruction, Refusal, SeedValue, Variant,
};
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
enum Piece {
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

        let omitted = |account: &&IdlAccount| self.instruction.absent == Absent::Omitted && self.absent(account);
        let present: Vec<&IdlAccount> = self.instruction.accounts.iter().filter(|account| !omitted(account)).collect();
        let named: Option<Vec<Value>> = present
            .into_iter()
            .map(|account| match self.absent(account) {
                true => Some(self.placeholder(account)),
                false => self.account(account),
            })
            .collect();
        let remaining = self.remaining_accounts();
        let accounts = named.zip(remaining).map(|(named, remaining)| [named, remaining].concat());
        let fields: Option<Vec<Vec<Piece>>> = match self.entry.data_segments.is_empty() {
            true => self.instruction.data.iter().map(|field| self.field(field)).collect(),
            false => {
                Some(self.entry.data_segments.iter().map(|segment| vec![Piece::Segment(segment.clone())]).collect())
            }
        };
        let pieces =
            std::iter::once(Piece::Bytes(self.instruction.discriminator.clone())).chain(fields?.into_iter().flatten());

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
            .filter(|path| !self.instruction.has_field(path))
            .map(|path| format!("{}/data/{path}", self.entry.pointer))
            .collect();
        let unknown_slots: Vec<String> = self
            .entry
            .bindings
            .iter()
            .filter(|binding| match &binding.slot {
                Slot::Account(name) => !self.instruction.accounts.iter().any(|account| &account.name == name),
                Slot::Data(path) => !self.instruction.has_field(path),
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
        if refined == Some(&Value::Null) {
            let message = format!("`{}` is not optional, so it cannot be absent", account.name);
            return self.refuse(Code::InvalidValue, &pointer, message, Remedy::Json("give the account"));
        }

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

        let flags = Flags { writable: field("writable").unwrap_or(account.writable), signer };
        let other_keys = refined.and_then(Value::as_object).filter(|_| refined.and_then(override_address) != refined);
        let others = other_keys.into_iter().flatten().filter(|(key, _)| !ACCOUNT_FIELDS.contains(&key.as_str()));
        let others = others.map(|(key, value)| (key.clone(), value.clone())).collect();

        Some(account_entry(&self.account_name(&account.name), address, flags, others))
    }

    /// Whether the entry sets the optional account to `null`.
    fn absent(&self, account: &IdlAccount) -> bool {
        account.optional && self.entry.accounts.get(&account.name) == Some(&Value::Null)
    }

    /// The program's address in the slot of an absent optional account.
    fn placeholder(&self, account: &IdlAccount) -> Value {
        let flags = Flags { writable: false, signer: false };

        account_entry(&self.account_name(&account.name), Value::from(self.idl.program.clone()), flags, Map::new())
    }

    /// The entry's `remainingAccounts`, each with the roles of the IDL's remaining accounts unless it
    /// sets them.
    fn remaining_accounts(&mut self) -> Option<Vec<Value>> {
        let pointer = format!("{}/remainingAccounts", self.entry.pointer);
        let written = &self.entry.remaining_accounts;
        let remaining = match (self.instruction.remaining.as_ref(), written.is_empty()) {
            (_, true) => return Some(Vec::new()),
            (Some(remaining), false) => remaining,
            (None, false) => {
                let message = format!("the IDL instruction `{}` takes no remaining accounts", self.instruction.name);
                return self.refuse(Code::UnresolvedSlot, &pointer, message, Remedy::Json("remove the key"));
            }
        };

        let lowered = written.iter().enumerate().map(|(at, value)| {
            let field = |key: &str| value.get(key).and_then(Value::as_bool);
            let address = override_address(value)?.clone();
            let signer = field("signer").or(remaining.signer)?;
            let flags = Flags { writable: field("writable").unwrap_or(remaining.writable), signer };
            let name = format!("{}{}", camel(&remaining.name), at.saturating_add(1));

            Some(account_entry(&name, address, flags, Map::new()))
        });
        let lowered: Option<Vec<Value>> = lowered.collect();

        match lowered {
            Some(accounts) => Some(accounts),
            None => self.refuse(
                Code::NoStaticForm,
                &pointer,
                "a remaining account needs an address, and a signer flag where the IDL leaves it open".into(),
                Remedy::Json("write \"address\" and \"signer\""),
            ),
        }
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

    /// The input that binds the account, or else its IDL name in lowerCamel. A name that an input of
    /// another account already takes gets the suffix `Account`.
    fn account_name(&self, name: &str) -> String {
        let taken = |camel: &str| {
            self.entry.bindings.iter().any(|binding| binding.input == camel && matches!(binding.slot, Slot::Account(_)))
        };
        let unbound = || match camel(name) {
            camel if taken(&camel) => format!("{camel}Account"),
            camel => camel,
        };

        self.entry.bound(&Slot::Account(name.to_owned())).map_or_else(unbound, str::to_owned)
    }

    fn field(&mut self, field: &DataField) -> Option<Vec<Piece>> {
        let DataField { path, field_type, constant } = field;
        let pointer = format!("{}/data/{path}", self.entry.pointer);
        let written = self.entry.data.get(path);

        if let FieldType::Enum(variants) = field_type {
            return self.variant(path, variants, written, &pointer);
        }

        if let Some(value) = written {
            return self.written(value, field_type, &pointer);
        }

        if let Some(bytes) = constant {
            return Some(vec![Piece::Bytes(bytes.clone())]);
        }

        // The `intents-builder` crate names the stated bytes of every builder instruction `bumps`.
        if self.entry.builder && *field_type == FieldType::Borsh && path.rsplit('.').next() == Some("bumps") {
            return Some(vec![Piece::Segment(json!({ "value": "{builder.bumps}", "encoding": "borsh" }))]);
        }

        if let FieldType::Unsupported(refusal) = field_type {
            return self.refused(&pointer, refusal);
        }

        let Some(input) = self.entry.bound(&Slot::Data(path.clone())) else {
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

    /// The bytes of a value that the entry writes in `data`: `null` for an absent option, a number, a
    /// `bool` or a text as a literal of the field's type, or a segment object as written.
    fn written(&mut self, value: &Value, field_type: &FieldType, pointer: &str) -> Option<Vec<Piece>> {
        let text = match value {
            Value::Null if matches!(field_type, FieldType::Option(_)) => return Some(vec![Piece::Bytes(vec![0])]),
            Value::Object(_) => return Some(vec![Piece::Segment(value.clone())]),
            Value::String(text) => text.clone(),
            Value::Bool(_) | Value::Number(_) => value.to_string(),
            Value::Null | Value::Array(_) => {
                let message = "the value does not fit the field".to_owned();
                return self.refuse(
                    Code::WrongType,
                    pointer,
                    message,
                    Remedy::Json("write a value of the field's type"),
                );
            }
        };
        let (tag, inner) = match field_type {
            FieldType::Option(inner) => (vec![1], inner.as_ref()),
            other @ (FieldType::Integer(_)
            | FieldType::Boolean
            | FieldType::PublicKey
            | FieldType::String
            | FieldType::Utf8Rest
            | FieldType::Borsh
            | FieldType::Enum(_)
            | FieldType::Unsupported(_)) => (Vec::new(), other),
        };
        let encoding = self.encoding(inner, pointer)?;
        let bytes = crate::encoding::parse(encoding)
            .ok_or_else(|| encoding.to_owned())
            .and_then(|name| crate::encoding::literal_bytes(name, &text));

        match bytes {
            Ok(bytes) => Some(vec![Piece::Bytes(tag.into_iter().chain(bytes).collect())]),
            Err(error) => {
                self.refuse(Code::InvalidValue, pointer, error, Remedy::Json("write a value of the field's type"))
            }
        }
    }

    /// The tag of the variant that the entry names in `data`, then the variant's fields.
    fn variant(
        &mut self,
        path: &str,
        variants: &[Variant],
        written: Option<&Value>,
        pointer: &str,
    ) -> Option<Vec<Piece>> {
        let name = written.and_then(Value::as_str);
        let Some((tag, variant)) = variants.iter().enumerate().find(|(_, variant)| Some(variant.name.as_str()) == name)
        else {
            let names: Vec<&str> = variants.iter().map(|variant| variant.name.as_str()).collect();
            let message = format!("the enum `{path}` needs one of the variants {}", names.join(", "));
            return self.refuse(Code::UnresolvedSlot, pointer, message, Remedy::Json("name the variant in \"data\""));
        };

        let tag = u8::try_from(tag).ok()?;
        let fields: Option<Vec<Vec<Piece>>> = variant.fields.iter().map(|inner| self.field(inner)).collect();

        Some(std::iter::once(Piece::Bytes(vec![tag])).chain(fields?.into_iter().flatten()).collect())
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

/// The roles of an account in a call.
pub(super) struct Flags {
    pub writable: bool,
    pub signer: bool,
}

/// An entry of the account table. The decompiler writes the flags after an address text, and before
/// an address object.
pub(super) fn account_entry(name: &str, address: Value, flags: Flags, others: Map<String, Value>) -> Value {
    let set = [("writable", flags.writable), ("signer", flags.signer)]
        .into_iter()
        .filter(|(_, set)| *set)
        .map(|(flag, _)| (flag.to_owned(), Value::Bool(true)));
    let name = ("name".to_owned(), Value::from(name));
    let entry: Map<String, Value> = match address.is_string() {
        true => [name, ("address".to_owned(), address)].into_iter().chain(set).chain(others).collect(),
        false => std::iter::once(name).chain(set).chain(others).chain([("address".to_owned(), address)]).collect(),
    };

    Value::Object(entry)
}

/// The keys of an account override that are not its address.
const ACCOUNT_FIELDS: [&str; 3] = ["address", "writable", "signer"];

/// The address an account override writes: the value itself, or its `address` key. An override with
/// an `address` key, or with only flags, is a set of fields, and passes its other keys, such as
/// `statedPayer`, to the account.
fn override_address(value: &Value) -> Option<&Value> {
    let fields_only = value.as_object().is_some_and(|object| {
        object.contains_key("address") || object.keys().all(|key| ACCOUNT_FIELDS.contains(&key.as_str()))
    });

    match fields_only {
        true => value.get("address"),
        false => Some(value),
    }
}

/// The pieces in order, with each run of constant bytes as one `hex` segment.
fn join_constants(pieces: impl Iterator<Item = Piece>) -> Vec<Value> {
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

/// A constant seed, as `utf8` when its bytes are printable text, and as an address when it is 32 bytes,
/// as the decompiler writes them.
fn constant_segment(bytes: &[u8]) -> Value {
    match std::str::from_utf8(bytes) {
        Ok(text) if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic()) => {
            json!({ "value": text, "encoding": "utf8" })
        }
        _ if bytes.len() == 32 => json!({ "value": bs58::encode(bytes).into_string(), "encoding": "address" }),
        _ => hex_segment(bytes),
    }
}

fn last(pointer: &str) -> &str {
    pointer.rsplit('/').next().unwrap_or(pointer)
}
