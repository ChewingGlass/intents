//! Resolves a program file into implementation documents, with the IDLs of its programs for what
//! they know.
//!
//! A program file holds `organization`, `programName`, `cluster`, an `idls` map ([`idls`]) and an
//! `implementations` map. `programName` is the first part of the id of each document of the file,
//! so a file of several programs still has one. Each entry names how its action is produced, and
//! every reference to an IDL item is `<idl>.<item>`:
//! - `"instruction": "<idl>.<instruction>"` calls that instruction directly.
//! - `"builder": "<idl>.<instruction>"` calls that instruction of a builder program. The document is
//!   a `program` recipe, and a `bytes` field named `bumps` takes `{builder.bumps}`.
//! - `"instructions"` is a composition of several calls ([`composition`]).
//! - `"recipe"` is explicit and needs no IDL.
//!
//! The resolver fills the account list, the flags, the PDA seeds, the ATAs, the discriminator and the
//! argument layout from the IDL, and the message from its display text. A key that the entry writes
//! overrides the IDL for that field. An input binds `accounts.<name>` or `data.<path>`. An input
//! whose value is an object declares an input of the implementation, with its `slot` as the binding.
//!
//! An `instruction` entry that writes no `postConditions` gets `invokesOnly` of the program of its
//! IDL. A builder entry gets none, because a read has none. An entry that writes
//! `"postConditions": []` gets none.
//!
//! The result is the implementation JSON that `compile_implementation` reads, so the explicit form
//! and the shortcut form go through the same checks and give the same bytes. A finding of that
//! compile maps back to the entry that the author edits ([`ResolvedDocument::locate`]).

mod anchor;
mod codama;
mod composition;
mod generated;
mod group;
mod idl;
#[cfg(test)]
mod idl_coverage_tests;
mod idl_pda;
#[cfg(test)]
mod idl_reference_tests;
mod idls;
mod include;
mod layout;
mod lower;
mod message;
mod restriction_sets;
#[cfg(test)]
mod restriction_tests;
mod stub;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tool_tests;

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::catalog::Catalog;
use crate::diagnostic::{Code, Diagnostic, Remedy, Report};
use crate::envelope::parse_json;
use crate::id::IdRange;
use crate::reader::Sink;
use composition::Call;
pub use group::resolve_interface_group;
pub use idls::{idl_texts, IdlTexts};
use idls::{Idls, NamedInstruction};
pub use include::Origin;
use include::{Includes, RawEntry};
use lower::{Lowered, Lowering};
use restriction_sets::RestrictionSets;
pub use stub::{stubs, Stub, Stubs, STUB_PREFIX};

/// The order of the keys of an implementation, as the decompiler writes them. Other keys follow.
pub(crate) const KEY_ORDER: [&str; 20] = [
    "spec",
    "kind",
    "id",
    "version",
    "cluster",
    "index",
    "annotations",
    "implements",
    "restrictions",
    "runs",
    "inputs",
    "reads",
    "applies",
    "message",
    "recipe",
    "measured",
    "postConditions",
    "names",
    "accountKinds",
    "statedSigners",
];

/// Keys that the resolver reads. The entry passes every other key to the implementation.
const RESOLVER_KEYS: [&str; 8] =
    ["inputs", "accounts", "remainingAccounts", "data", "builder", "instruction", "instructions", "outputs"];

/// A slot of the instruction that an interface input binds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    Account(String),
    Data(String),
}

#[derive(Clone)]
pub(crate) struct Binding {
    pub input: String,
    pub slot: Slot,
    /// The label of the composition call whose slot it binds.
    pub label: Option<String>,
}

/// The label and the slot of `instructions.<label>.accounts.<name>`, `accounts.<name>`,
/// `instructions.<label>.data.<path>` or `data.<path>`.
fn binding(input: &str, text: &str) -> Option<Binding> {
    let (label, slot) = match text.strip_prefix("instructions.").and_then(|rest| rest.split_once('.')) {
        Some((label, slot)) => (Some(label.to_owned()), slot),
        None => (None, text),
    };
    let slot = match slot.split_once('.')? {
        ("accounts", name) => Slot::Account(name.to_owned()),
        ("data", path) => Slot::Data(path.to_owned()),
        _ => return None,
    };

    Some(Binding { input: input.to_owned(), slot, label })
}

/// One entry of the `implementations` map, as the resolver reads it.
pub(crate) struct Entry {
    pub pointer: String,
    pub file: Option<PathBuf>,
    /// The key of the entry, which names the document.
    pub key: String,
    /// The `<idl>.<instruction>` that the entry calls.
    pub instruction: String,
    /// The entry calls a builder program, so its document is a `program` recipe.
    pub builder: bool,
    /// The `outputs` of the recipe: the account that each output is.
    pub outputs: Option<Value>,
    /// The calls of a composition, or none.
    pub calls: Vec<Call>,
    pub bindings: Vec<Binding>,
    /// The inputs of the implementation that the entry declares, in the document's form.
    pub declared_inputs: Vec<Value>,
    /// The inputs that may be absent, which an option field takes in borsh.
    pub optional_inputs: Vec<String>,
    pub accounts: Map<String, Value>,
    /// The accounts after the IDL's named accounts, as account overrides.
    pub remaining_accounts: Vec<Value>,
    pub data: Map<String, Value>,
    /// The whole data when `data` is a list. It replaces the layout of the IDL.
    pub data_segments: Vec<Value>,
    pub passed: Map<String, Value>,
}

impl Entry {
    /// An entry with a `recipe`, whose keys all pass to the implementation unread.
    fn explicit(raw: &RawEntry) -> Self {
        let Origin { file, pointer } = raw.origin.clone();

        Self { pointer, file, key: raw.key.clone(), passed: raw.object.clone(), ..Self::empty("") }
    }

    /// An entry of `instruction` that writes nothing.
    pub(crate) fn empty(instruction: &str) -> Self {
        Self {
            pointer: String::new(),
            file: None,
            key: instruction.to_owned(),
            instruction: instruction.to_owned(),
            builder: false,
            outputs: None,
            calls: Vec::new(),
            bindings: Vec::new(),
            declared_inputs: Vec::new(),
            optional_inputs: Vec::new(),
            accounts: Map::new(),
            remaining_accounts: Vec::new(),
            data: Map::new(),
            data_segments: Vec::new(),
            passed: Map::new(),
        }
    }

    pub fn bound(&self, slot: &Slot) -> Option<&str> {
        self.bindings.iter().find(|binding| &binding.slot == slot).map(|binding| binding.input.as_str())
    }
}

/// The settings of the program file that every entry shares, and its raw entries.
struct ProgramFile<'v> {
    organization: &'v str,
    program_name: &'v str,
    cluster: &'v Value,
    entries: Vec<RawEntry>,
    restriction_sets: RestrictionSets,
}

/// The documents of a program file: generated interfaces, then implementations.
#[derive(Debug)]
pub struct CompiledProgram {
    pub interfaces: Vec<crate::CompiledInterface>,
    pub implementations: Vec<crate::CompiledImplementation>,
}

/// An implementation document that one entry resolved to.
#[derive(Debug)]
pub struct ResolvedDocument {
    pub value: Value,
    pub origin: Origin,
    /// The keys that the entry wrote. A finding below one of them keeps its pointer below the entry.
    pub written: Vec<String>,
}

impl ResolvedDocument {
    /// The report of this document's compile, with each pointer in the file that the author edits.
    pub fn locate(&self, report: Report) -> Report {
        let diagnostics = report.diagnostics.into_iter().map(|diagnostic| {
            let key = diagnostic.pointer.split('/').nth(1).unwrap_or_default();
            let written = self.written.iter().any(|written| written == key);
            let pointer = match written {
                true => format!("{}{}", self.origin.pointer, diagnostic.pointer),
                false => self.origin.pointer.clone(),
            };
            let located = Diagnostic { pointer, ..diagnostic }.in_file(self.origin.file.clone());

            match !written && key == "message" {
                true => located.at_node("the display text of the IDL"),
                false => located,
            }
        });

        Report { diagnostics: diagnostics.collect(), syntax: report.syntax }
    }
}

/// An entry's recipe, and the IDL's display text that gives its default message.
struct Resolved {
    recipe: Value,
    display_text: Option<String>,
}

impl Catalog {
    /// Resolves every entry of a program file against `idls`, and compiles each document. The text
    /// has no path, so an include is refused.
    pub fn compile_program(&mut self, program: &str, idls: &IdlTexts) -> Result<CompiledProgram, Report> {
        self.compile_resolved(ProgramText { text: program, path: None }, idls)
    }

    /// Reads the program file at `path`, its includes and its IDLs, and compiles each document.
    pub fn compile_program_file(&mut self, path: &Path) -> Result<CompiledProgram, Report> {
        let unreadable = |error: std::io::Error| Report {
            diagnostics: vec![Diagnostic::new(Code::InvalidJson, "", format!("{}: {error}", path.display()))],
            syntax: None,
        };
        let text = std::fs::read_to_string(path).map_err(unreadable)?;
        let program = ProgramText { text: &text, path: Some(path) };

        self.compile_resolved(program, &idl_texts(program)?)
    }

    fn compile_resolved(&mut self, program: ProgramText<'_>, idls: &IdlTexts) -> Result<CompiledProgram, Report> {
        let documents = resolve_program(program, idls, self)?;
        let (interfaces, implementations): (Vec<_>, Vec<_>) =
            documents.iter().partition(|document| document.value.get("kind").is_some_and(|kind| kind == "interface"));

        let interfaces = interfaces
            .iter()
            .map(|document| {
                self.compile_interface(&document.value.to_string()).cloned().map_err(|report| document.locate(report))
            })
            .collect::<Result<_, _>>()?;
        let implementations = implementations
            .iter()
            .map(|document| {
                self.compile_implementation(&document.value.to_string())
                    .cloned()
                    .map_err(|report| document.locate(report))
            })
            .collect::<Result<_, _>>()?;

        Ok(CompiledProgram { interfaces, implementations })
    }
}

/// A program file's text, and its path when it was read from disk. Includes and IDLs resolve from the
/// path.
#[derive(Clone, Copy)]
pub struct ProgramText<'t> {
    pub text: &'t str,
    pub path: Option<&'t Path>,
}

/// The implementation JSON of each entry, in file order.
pub fn resolve_program(
    program: ProgramText<'_>,
    idls: &IdlTexts,
    catalog: &Catalog,
) -> Result<Vec<ResolvedDocument>, Report> {
    let value = parse_json(program.text)?;
    let mut sink = Sink::default();
    let idls = Idls::parse(idls, &value, &mut sink);
    let documents = read_file(&value, program.path, &mut sink).map(|file| {
        file.entries
            .iter()
            .flat_map(|entry| {
                let mut entry_sink = Sink::default();
                let resolved = expanded(entry, &idls, &mut entry_sink)
                    .and_then(|entry| read_entry(&entry, catalog, &mut entry_sink))
                    .and_then(|read| resolve_entry(&file, read, &idls, &mut entry_sink));
                entry_sink
                    .into_diagnostics()
                    .into_iter()
                    .for_each(|finding| sink.push(finding.in_file(entry.origin.file.clone())));
                resolved.unwrap_or_default()
            })
            .collect::<Vec<_>>()
    });

    sink.into_result(documents)
}

/// The entry with each PDA that it names by an IDL account written out ([`idl_pda`]).
fn expanded(entry: &RawEntry, idls: &Idls, sink: &mut Sink) -> Option<RawEntry> {
    match idl_pda::expand_entry(entry, idls) {
        Ok(raw) => Some(raw),
        Err(message) => {
            let diagnostic = Diagnostic::new(Code::UnresolvedSlot, &entry.origin.pointer, message);
            sink.push(
                diagnostic.remedy(Remedy::Json("name an IDL account that has a PDA, and give each of its seeds")),
            );
            None
        }
    }
}

fn read_file<'v>(value: &'v Value, path: Option<&Path>, sink: &mut Sink) -> Option<ProgramFile<'v>> {
    let string = |key: &str| value.get(key).and_then(Value::as_str);
    let missing = ["organization", "programName", "cluster"].into_iter().find(|key| value.get(key).is_none());

    if let Some(key) = missing {
        sink.push(Diagnostic::new(Code::MissingKey, "", format!("missing the key `{key}`")));
        return None;
    }

    let origin = Origin { file: path.map(Path::to_path_buf), pointer: "/implementations".to_owned() };
    let mut includes = Includes::new(path, sink);
    let entries = value.get("implementations").map(|map| includes.entries(map, &origin)).unwrap_or_default();
    let restriction_sets = RestrictionSets::read(value.get("restrictions"), sink);

    Some(ProgramFile {
        organization: string("organization")?,
        program_name: string("programName")?,
        cluster: value.get("cluster")?,
        entries,
        restriction_sets,
    })
}

fn read_entry(entry: &RawEntry, catalog: &Catalog, sink: &mut Sink) -> Option<Entry> {
    let RawEntry { key, object: raw, origin } = entry;
    let pointer = &origin.pointer;
    let builder = raw.get("builder").and_then(Value::as_str);
    let named_instruction = raw.get("instruction").and_then(Value::as_str);
    let composition = raw.get("instructions").is_some();

    if raw.contains_key("recipe") {
        return Some(Entry::explicit(entry));
    }

    let Some(instruction) = builder.or(named_instruction).or(composition.then_some("")) else {
        let message = "missing the key `instruction`, `builder`, `instructions` or `recipe`";
        sink.push(Diagnostic::new(Code::MissingKey, pointer, message).remedy(Remedy::Json(
            "name the IDL instruction that produces the action, as \"instruction\": \"<idl>.<instruction>\"",
        )));
        return None;
    };

    let wrong_type = [("inputs", false), ("accounts", false), ("data", true)]
        .into_iter()
        .find(|(key, list)| raw.get(*key).is_some_and(|value| !value.is_object() && !(*list && value.is_array())));

    if let Some((key, _)) = wrong_type {
        sink.push(Diagnostic::new(Code::WrongType, &format!("{pointer}/{key}"), format!("`{key}` has the wrong type")));
        return None;
    }

    let inputs = Inputs::read(raw.get("inputs"), pointer, sink);
    let optional_inputs = optional_inputs(raw, catalog).into_iter().chain(inputs.optional()).collect::<Vec<_>>();
    let calls = composition::calls(raw, pointer, &inputs.bindings, &optional_inputs, sink)?;
    let object = |key: &str| raw.get(key).and_then(Value::as_object).cloned().unwrap_or_default();

    Some(Entry {
        pointer: pointer.clone(),
        file: origin.file.clone(),
        key: key.clone(),
        instruction: instruction.to_owned(),
        builder: builder.is_some(),
        outputs: raw.get("outputs").cloned(),
        optional_inputs,
        bindings: inputs.bindings.into_iter().filter(|binding| binding.label.is_none()).collect(),
        declared_inputs: inputs.declared,
        calls,
        accounts: object("accounts"),
        remaining_accounts: raw.get("remainingAccounts").and_then(Value::as_array).cloned().unwrap_or_default(),
        data: object("data"),
        data_segments: raw.get("data").and_then(Value::as_array).cloned().unwrap_or_default(),
        passed: raw
            .iter()
            .filter(|(key, _)| !RESOLVER_KEYS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    })
}

/// The `inputs` of an entry: each text binds a slot, and each object declares an input of the
/// implementation, which binds its `slot` when it states one.
struct Inputs {
    bindings: Vec<Binding>,
    declared: Vec<Value>,
}

impl Inputs {
    fn read(inputs: Option<&Value>, pointer: &str, sink: &mut Sink) -> Self {
        let mut read = Self { bindings: Vec::new(), declared: Vec::new() };

        for (input, value) in inputs.and_then(Value::as_object).into_iter().flatten() {
            let slot = match value {
                Value::Object(declaration) => {
                    let fields = declaration.iter().filter(|(key, _)| key.as_str() != "slot");
                    let named = [("name".to_owned(), Value::from(input.clone()))].into_iter();
                    read.declared.push(Value::Object(
                        named.chain(fields.map(|(field, inner)| (field.clone(), inner.clone()))).collect(),
                    ));
                    declaration.get("slot")
                }
                Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_) => Some(value),
            };
            let Some(slot) = slot else { continue };

            match slot.as_str().and_then(|text| binding(input, text)) {
                Some(bound) => read.bindings.push(bound),
                None => {
                    let message = format!("the slot of `{input}` is not `accounts.<name>` or `data.<path>`");
                    sink.push(Diagnostic::new(Code::InvalidValue, &format!("{pointer}/inputs/{input}"), message));
                }
            }
        }

        read
    }

    /// The declared inputs that state `"optional": true`.
    fn optional(&self) -> impl Iterator<Item = String> + '_ {
        self.declared
            .iter()
            .filter(|input| input.get("optional") == Some(&Value::Bool(true)))
            .filter_map(|input| Some(input.get("name")?.as_str()?.to_owned()))
    }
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

/// The documents of one entry: its generated interface when it has no `implements`, then its
/// implementation.
fn resolve_entry(
    file: &ProgramFile<'_>,
    mut entry: Entry,
    idls: &Idls,
    sink: &mut Sink,
) -> Option<Vec<ResolvedDocument>> {
    let generates = !entry.passed.contains_key("implements")
        && !entry.passed.contains_key("recipe")
        && !entry.builder
        && entry.calls.is_empty();
    let target = idls.instruction(&entry.instruction).ok().map(|found| found.instruction);
    let generated = target.filter(|_| generates).map(|instruction| generated::inputs(instruction, &entry));
    let interface_id = format!("{}/{}.generated.{}", file.organization, file.program_name, camel(&entry.key));
    let written = entry.passed.clone();

    if let Some(inputs) = &generated {
        generated::bind(&mut entry, inputs, &interface_id);
    }

    let implementation = implementation(file, &entry, idls, sink)?;
    let implementation = ResolvedDocument { written: written.keys().cloned().collect(), ..implementation };
    let (Some(inputs), Some(instruction)) = (generated, target) else { return Some(vec![implementation]) };

    let display = implementation.value.get("message").and_then(Value::as_str).unwrap_or_default();
    let words = generated::keywords(file.program_name, &instruction.name, display);
    let field = |key: &str| implementation.value.get(key).and_then(Value::as_str).unwrap_or_default();
    let parts = generated::InterfaceParts {
        id: &interface_id,
        implementation: field("id"),
        version: field("version"),
        display: field("message"),
        words,
    };
    let interface = generated::interface(&parts, &inputs, &written);
    let interface = ResolvedDocument { value: interface, origin: implementation.origin.clone(), written: Vec::new() };

    Some(vec![interface, implementation])
}

fn implementation(file: &ProgramFile<'_>, entry: &Entry, idls: &Idls, sink: &mut Sink) -> Option<ResolvedDocument> {
    let lowered = match entry.passed.contains_key("recipe") {
        true => None,
        false if !entry.calls.is_empty() => {
            Some(Resolved { recipe: composition::recipe(&entry.calls, idls, sink)?, display_text: None })
        }
        false => Some(from_idl(entry, idls, sink)?),
    };
    let message = match (lowered.as_ref().map(|resolved| &resolved.display_text), entry.passed.contains_key("message"))
    {
        (Some(Some(text)), false) => Some(message::translate(text, entry, sink)?),
        (Some(None), false) => {
            let diagnostic = Diagnostic::new(Code::MissingKey, &entry.pointer, "no message");
            sink.push(diagnostic.remedy(Remedy::Json("write the \"message\"")));
            return None;
        }
        _ => None,
    };

    let id = format!("{}/{}.{}", file.organization, file.program_name, camel(&entry.key));
    let mut document = Map::new();
    document.insert("spec".into(), Value::from("intents@1"));
    document.insert("kind".into(), Value::from("implementation"));
    document.insert("id".into(), Value::from(id));
    document.insert("cluster".into(), file.cluster.clone());
    document.insert("version".into(), Value::from("1.0.0"));
    document.extend(entry.passed.clone());
    let restrictions = file.restriction_sets.resolve(entry.passed.get("restrictions"), &entry.pointer, sink)?;
    document.insert("restrictions".into(), restrictions);
    document.extend(message.map(|text| ("message".to_owned(), Value::from(text))));
    if !entry.declared_inputs.is_empty() {
        document.insert("inputs".into(), Value::Array(entry.declared_inputs.clone()));
    }

    let single = lowered.is_some() && !entry.builder && entry.calls.is_empty();
    let program = idls.instruction(&entry.instruction).ok().filter(|_| single).map(|found| &found.idl.program);
    if let (Some(program), None) = (program, document.get("postConditions")) {
        document.insert("postConditions".into(), serde_json::json!([{ "invokesOnly": [program] }]));
    }

    if document.get("postConditions") == Some(&serde_json::json!([])) {
        document.remove("postConditions");
    }

    document.extend(lowered.map(|resolved| ("recipe".to_owned(), with_outputs(resolved.recipe, &entry.outputs))));
    let layouts: Vec<layout::ProgramLayouts<'_>> = idls
        .all()
        .map(|(name, idl)| layout::ProgramLayouts { name, program: &idl.program, accounts: &idl.accounts })
        .collect();
    let document = match layout::resolve_fields(&Value::Object(document), &layouts) {
        Ok(Value::Object(resolved)) => resolved,
        Ok(_) => return None,
        Err(message) => {
            let diagnostic = Diagnostic::new(Code::UnresolvedSlot, &entry.pointer, message);
            sink.push(
                diagnostic.remedy(Remedy::Json("name an account type or a fixed-offset field of an IDL account")),
            );
            return None;
        }
    };
    let known = KEY_ORDER.iter().filter_map(|key| Some(((*key).to_owned(), document.get(*key)?.clone())));
    let others = document.iter().filter(|(key, _)| !KEY_ORDER.contains(&key.as_str()));
    let ordered: Map<String, Value> = known.chain(others.map(|(key, value)| (key.clone(), value.clone()))).collect();

    Some(ResolvedDocument {
        value: Value::Object(ordered),
        origin: Origin { file: entry.file.clone(), pointer: entry.pointer.clone() },
        written: entry.passed.keys().cloned().collect(),
    })
}

fn from_idl(entry: &Entry, idls: &Idls, sink: &mut Sink) -> Option<Resolved> {
    let key = if entry.builder { "builder" } else { "instruction" };
    let NamedInstruction { idl, instruction } = match idls.instruction(&entry.instruction) {
        Ok(found) => found,
        Err(message) => {
            let pointer = format!("{}/{key}", entry.pointer);
            let diagnostic = Diagnostic::new(Code::UnresolvedSlot, &pointer, message);
            sink.push(diagnostic.remedy(Remedy::Json("name an instruction of an IDL of \"idls\"")));
            return None;
        }
    };

    let program = Value::from(idl.program.clone());
    let lowered = Lowering { idl, instruction, entry, sink, current: 0 }.lower()?;

    let recipe = match entry.builder {
        true => serde_json::json!({
            "kind": "program",
            "program": program,
            "accounts": lowered.accounts,
            "data": lowered.data,
        }),
        false => static_recipe(program, lowered),
    };

    Some(Resolved { recipe, display_text: instruction.message.clone() })
}

fn with_outputs(mut recipe: Value, outputs: &Option<Value>) -> Value {
    if let (Some(fields), Some(outputs)) = (recipe.as_object_mut(), outputs) {
        fields.insert("outputs".to_owned(), outputs.clone());
    }

    recipe
}

fn static_recipe(program: Value, lowered: Lowered) -> Value {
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
