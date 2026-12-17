//! Resolves a program file into implementation documents, with the program's IDL for what it knows.
//!
//! A program file holds `organization`, `programName`, `cluster`, an optional `idl`, and an
//! `instructions` map. Each entry is keyed by the IDL's instruction name. The resolver fills the
//! account list, the flags, the PDA seeds, the ATAs, the discriminator and the argument layout from
//! the IDL, and the message from its display text. A key that the entry writes overrides the IDL
//! for that field. An entry with a `recipe`, or a file with no `idl`, is explicit and needs no IDL.
//!
//! The result is the implementation JSON that `compile_implementation` reads, so the explicit form
//! and the shortcut form go through the same checks and give the same bytes.

mod anchor;
mod codama;
mod idl;
mod lower;
mod message;
#[cfg(test)]
mod tests;

use serde_json::{Map, Value};

use crate::catalog::Catalog;
use crate::diagnostic::{Code, Diagnostic, Report};
use crate::envelope::parse_json;
use crate::id::IdRange;
use crate::reader::Sink;
use idl::Idl;
use lower::{join_constants, Lowered, Lowering, Piece};

/// Keys that the resolver reads. The entry passes every other key to the implementation.
const RESOLVER_KEYS: [&str; 5] = ["inputs", "accounts", "data", "discriminator", "program"];

/// A slot of the instruction that an interface input binds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    Account(String),
    Data(String),
}

pub(crate) struct Binding {
    pub input: String,
    pub slot: Slot,
}

/// One entry of the `instructions` map, as the resolver reads it.
pub(crate) struct Entry {
    pub pointer: String,
    pub instruction: String,
    pub bindings: Vec<Binding>,
    /// The interface inputs that may be absent, which an option field takes in borsh.
    pub optional_inputs: Vec<String>,
    pub accounts: Map<String, Value>,
    pub data: Map<String, Value>,
    /// The whole data when `data` is a list. It replaces the layout of the IDL.
    pub data_segments: Vec<Value>,
    pub discriminator: Option<Vec<u8>>,
    pub program: Option<Value>,
    pub passed: Map<String, Value>,
}

impl Entry {
    pub fn bound(&self, slot: &Slot) -> Option<&str> {
        self.bindings.iter().find(|binding| &binding.slot == slot).map(|binding| binding.input.as_str())
    }
}

/// The settings of the program file that every entry shares, and its raw entries.
struct ProgramFile<'v> {
    organization: &'v str,
    program_name: &'v str,
    cluster: &'v Value,
    idl_program: Option<&'v str>,
    entries: Vec<RawEntry<'v>>,
}

struct RawEntry<'v> {
    pointer: String,
    instruction: String,
    object: &'v Map<String, Value>,
}

/// An entry's recipe, and the IDL's display text that gives its default message.
struct Resolved {
    recipe: Value,
    display_text: Option<String>,
}

impl Catalog {
    /// Resolves every entry of a program file against `idl`, and compiles each implementation.
    pub fn compile_program(
        &mut self,
        program: &str,
        idl: Option<&str>,
    ) -> Result<Vec<crate::CompiledImplementation>, Report> {
        let documents = resolve_program(program, idl, self)?;

        documents.iter().map(|document| self.compile_implementation(&document.to_string()).cloned()).collect()
    }
}

/// The implementation JSON of each entry, in file order.
pub(crate) fn resolve_program(program: &str, idl: Option<&str>, catalog: &Catalog) -> Result<Vec<Value>, Report> {
    let value = parse_json(program)?;
    let mut sink = Sink::default();
    let idl = idl.and_then(|text| match Idl::parse(text) {
        Ok(idl) => Some(idl),
        Err(error) => {
            sink.push(
                Diagnostic::new(Code::InvalidValue, "/idl", error).help("give an Anchor IDL or a Codama v2 tree"),
            );
            None
        }
    });
    let documents = read_file(&value, &mut sink).map(|file| {
        file.entries
            .iter()
            .filter_map(|raw| {
                let entry = read_entry(raw, catalog, &mut sink)?;
                resolve_entry(&file, &entry, idl.as_ref(), &mut sink)
            })
            .collect::<Vec<_>>()
    });

    sink.into_result(documents)
}

fn read_file<'v>(value: &'v Value, sink: &mut Sink) -> Option<ProgramFile<'v>> {
    let string = |key: &str| value.get(key).and_then(Value::as_str);
    let missing =
        ["organization", "programName", "cluster", "instructions"].into_iter().find(|key| value.get(key).is_none());

    if let Some(key) = missing {
        sink.push(Diagnostic::new(Code::MissingKey, "", format!("missing the key `{key}`")));
        return None;
    }

    let entries = value.get("instructions")?.as_object()?.iter().flat_map(|(key, entry)| match entry.as_array() {
        Some(list) => list
            .iter()
            .enumerate()
            .map(|(index, entry)| (format!("/instructions/{key}/{index}"), key, entry))
            .collect::<Vec<_>>(),
        None => vec![(format!("/instructions/{key}"), key, entry)],
    });
    let entries: Vec<RawEntry<'v>> = entries
        .filter_map(|(pointer, key, entry)| match entry.as_object() {
            Some(object) if !object.contains_key("include") => {
                Some(RawEntry { pointer, instruction: key.clone(), object })
            }
            Some(_) => {
                sink.push(Diagnostic::new(Code::InvalidValue, &pointer, "an include").help("write the entry inline"));
                None
            }
            None => {
                sink.push(Diagnostic::new(Code::WrongType, &pointer, "expected an object or a list of objects"));
                None
            }
        })
        .collect();

    Some(ProgramFile {
        organization: string("organization")?,
        program_name: string("programName")?,
        cluster: value.get("cluster")?,
        idl_program: value.get("idl").and_then(|idl| idl.get("program")).and_then(Value::as_str),
        entries,
    })
}

fn read_entry(raw_entry: &RawEntry<'_>, catalog: &Catalog, sink: &mut Sink) -> Option<Entry> {
    let RawEntry { pointer, instruction, object: raw } = raw_entry;
    let wrong_type = [("inputs", false), ("accounts", false), ("data", true)]
        .into_iter()
        .find(|(key, list)| raw.get(*key).is_some_and(|value| !value.is_object() && !(*list && value.is_array())));

    if let Some((key, _)) = wrong_type {
        sink.push(Diagnostic::new(Code::WrongType, &format!("{pointer}/{key}"), format!("`{key}` has the wrong type")));
        return None;
    }

    let bindings: Vec<Binding> = raw
        .get("inputs")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(input, slot)| {
            let slot = match slot.as_str().and_then(|slot| slot.split_once('.')) {
                Some(("accounts", name)) => Slot::Account(name.to_owned()),
                Some(("data", path)) => Slot::Data(path.to_owned()),
                _ => {
                    let message = format!("the slot of `{input}` is not `accounts.<name>` or `data.<path>`");
                    sink.push(Diagnostic::new(Code::InvalidValue, &format!("{pointer}/inputs/{input}"), message));
                    return None;
                }
            };

            Some(Binding { input: input.clone(), slot })
        })
        .collect();
    let object = |key: &str| raw.get(key).and_then(Value::as_object).cloned().unwrap_or_default();
    let discriminator = match raw.get("discriminator").and_then(Value::as_str) {
        Some(text) => Some(idl::hex(text).or_else(|| {
            sink.push(Diagnostic::new(Code::InvalidValue, &format!("{pointer}/discriminator"), "expected hex"));
            None
        })?),
        None => None,
    };

    Some(Entry {
        pointer: pointer.clone(),
        instruction: instruction.clone(),
        optional_inputs: optional_inputs(raw, catalog),
        bindings,
        accounts: object("accounts"),
        data: object("data"),
        data_segments: raw.get("data").and_then(Value::as_array).cloned().unwrap_or_default(),
        discriminator,
        program: raw.get("program").cloned(),
        passed: raw
            .iter()
            .filter(|(key, _)| !RESOLVER_KEYS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    })
}

/// The inputs of the implemented interface that may be absent.
fn optional_inputs(raw: &Map<String, Value>, catalog: &Catalog) -> Vec<String> {
    let range = raw.get("implements").and_then(Value::as_str).and_then(|text| IdRange::parse(text).ok());
    let interface = range.and_then(|range| catalog.interface(&range));

    interface
        .into_iter()
        .flat_map(|interface| interface.schema.inputs.iter())
        .filter(|input| input.shape.optional)
        .map(|input| input.name.clone())
        .collect()
}

fn resolve_entry(file: &ProgramFile<'_>, entry: &Entry, idl: Option<&Idl>, sink: &mut Sink) -> Option<Value> {
    let lowered = match (entry.passed.contains_key("recipe"), idl) {
        (true, _) => None,
        (false, Some(idl)) => Some(from_idl(file, entry, idl, sink)?),
        (false, None) => Some(explicit(entry, sink)?),
    };
    let message = match (lowered.as_ref().map(|resolved| &resolved.display_text), entry.passed.contains_key("message"))
    {
        (Some(Some(text)), false) => Some(message::translate(text, entry, sink)?),
        (Some(None), false) => {
            sink.push(Diagnostic::new(Code::MissingKey, &entry.pointer, "no message").help("write the \"message\""));
            return None;
        }
        _ => None,
    };

    let id = format!("{}/{}.{}", file.organization, file.program_name, camel(&entry.instruction));
    let mut document = Map::new();
    document.insert("spec".into(), Value::from("intents@1"));
    document.insert("kind".into(), Value::from("implementation"));
    document.insert("id".into(), Value::from(id));
    document.insert("cluster".into(), file.cluster.clone());
    document.extend(entry.passed.clone());
    document.extend(message.map(|text| ("message".to_owned(), Value::from(text))));
    document.extend(lowered.map(|resolved| ("recipe".to_owned(), resolved.recipe)));

    Some(Value::Object(document))
}

fn from_idl(file: &ProgramFile<'_>, entry: &Entry, idl: &Idl, sink: &mut Sink) -> Option<Resolved> {
    if file.idl_program.is_some_and(|program| program != idl.program) {
        let message = format!("the IDL is of program {}", idl.program);
        sink.push(Diagnostic::new(Code::InvalidValue, "/idl/program", message).help("give the IDL of this program"));
        return None;
    }

    let Some(instruction) = idl.instruction(&entry.instruction) else {
        let message = format!("the IDL has no instruction `{}`", entry.instruction);
        let pointer = &entry.pointer;
        sink.push(
            Diagnostic::new(Code::UnresolvedSlot, pointer, message).at_key().help("fix the name, or remove the key"),
        );
        return None;
    };

    let program = entry.program.clone().unwrap_or_else(|| Value::from(idl.program.clone()));
    let lowered = Lowering { idl, instruction, entry, sink }.lower()?;

    Some(Resolved { recipe: recipe(program, lowered), display_text: instruction.message.clone() })
}

/// The recipe that an entry with no IDL states key by key.
fn explicit(entry: &Entry, sink: &mut Sink) -> Option<Resolved> {
    let Some(program) = entry.program.clone() else {
        sink.push(
            Diagnostic::new(Code::MissingKey, &entry.pointer, "missing the key `program`").help("add an \"idl\""),
        );
        return None;
    };

    let accounts = entry.accounts.iter().map(|(name, account)| {
        let mut account = account.as_object().cloned().unwrap_or_default();
        account.insert("name".into(), Value::from(name.clone()));
        Value::Object(account)
    });
    let segments = entry.data_segments.iter().cloned().map(Piece::Segment);
    let pieces = std::iter::once(Piece::Bytes(entry.discriminator.clone().unwrap_or_default())).chain(segments);
    let lowered = Lowered { accounts: accounts.collect(), data: join_constants(pieces) };

    Some(Resolved { recipe: recipe(program, lowered), display_text: None })
}

fn recipe(program: Value, lowered: Lowered) -> Value {
    let names: Vec<Value> = lowered.accounts.iter().filter_map(|account| account.get("name").cloned()).collect();

    serde_json::json!({
        "kind": "static",
        "accounts": lowered.accounts,
        "instructions": [{ "program": program, "accounts": names, "data": lowered.data }]
    })
}

/// `snake_case` in lowerCamel, as the documents name accounts and inputs.
pub(crate) fn camel(name: &str) -> String {
    name.split('_')
        .enumerate()
        .map(|(index, part)| match index {
            0 => part.to_owned(),
            _ => part.chars().take(1).flat_map(char::to_uppercase).chain(part.chars().skip(1)).collect(),
        })
        .collect()
}
