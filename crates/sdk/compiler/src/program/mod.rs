//! Resolves a program file into implementation documents, with the program's IDL for what it knows.
//!
//! A program file holds `organization`, `programName`, `cluster`, an optional `idl`, and an
//! `instructions` map. Each entry is keyed by the IDL's instruction name. The resolver fills the
//! account list, the flags, the PDA seeds, the ATAs, the discriminator and the argument layout from
//! the IDL, and the message from its display text. A key that the entry writes overrides the IDL
//! for that field. An entry with a `recipe` is explicit and needs no IDL.
//!
//! The `implementations` map holds the documents that the entry key names:
//! - `"instruction": "<name>"` calls that instruction of the main IDL, as an `instructions` entry.
//! - `"builder": "<name>"` calls that instruction of the builder IDL ([`idls`]). The document is a
//!   `program` recipe, and a `bytes` field named `bumps` takes `{builder.bumps}`.
//! - `"recipe"` is explicit.
//!
//! An entry that calls an instruction of the main IDL and writes no `postConditions` gets
//! `invokesOnly` of the IDL's program. A builder entry gets none, because a read has none. An entry
//! that writes `"postConditions": []` gets none.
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
use idl::Idl;
use idls::Idls;
pub use idls::{idl_texts, IdlTexts};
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

/// One entry of the `instructions` map, as the resolver reads it.
pub(crate) struct Entry {
    pub pointer: String,
    pub file: Option<PathBuf>,
    /// The key of the entry, which names the document.
    pub key: String,
    /// The IDL instruction that the entry calls.
    pub instruction: String,
    /// The entry calls a builder program, so its document is a `program` recipe.
    pub builder: bool,
    /// The `outputs` of the recipe: the account that each output is.
    pub outputs: Option<Value>,
    /// The calls of a composition, or none.
    pub calls: Vec<Call>,
    pub bindings: Vec<Binding>,
    /// The interface inputs that may be absent, which an option field takes in borsh.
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

        Self { pointer, file, passed: raw.object.clone(), ..Self::empty(&raw.key) }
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
    entries: Vec<ProgramEntry>,
    restriction_sets: RestrictionSets,
}

/// An entry of the `instructions` map, or of the `implementations` map, which holds the documents
/// that are not one instruction. Those are explicit, with a `recipe`.
struct ProgramEntry {
    raw: RawEntry,
    standalone: bool,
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
    /// Resolves every entry of a program file against `idl`, and compiles each document. The text has
    /// no path, so an include is refused.
    pub fn compile_program(&mut self, program: &str, idl: Option<&str>) -> Result<CompiledProgram, Report> {
        self.compile_resolved(ProgramText { text: program, path: None }, &IdlTexts::main(idl))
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
                    .for_each(|finding| sink.push(finding.in_file(entry.raw.origin.file.clone())));
                resolved.unwrap_or_default()
            })
            .collect::<Vec<_>>()
    });

    sink.into_result(documents)
}

/// The entry with each PDA that it names by an IDL account written out ([`idl_pda`]).
fn expanded(entry: &ProgramEntry, idls: &Idls, sink: &mut Sink) -> Option<ProgramEntry> {
    match idl_pda::expand_entry(&entry.raw, idls) {
        Ok(raw) => Some(ProgramEntry { raw, standalone: entry.standalone }),
        Err(message) => {
            let diagnostic = Diagnostic::new(Code::UnresolvedSlot, &entry.raw.origin.pointer, message);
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

    let mut includes = Includes::new(path, sink);
    let entries = [("instructions", false), ("implementations", true)]
        .into_iter()
        .filter_map(|(key, standalone)| Some((value.get(key)?, key, standalone)))
        .flat_map(|(map, key, standalone)| {
            let origin = Origin { file: path.map(Path::to_path_buf), pointer: format!("/{key}") };
            includes.entries(map, &origin).into_iter().map(move |raw| ProgramEntry { raw, standalone })
        })
        .collect();

    let restriction_sets = RestrictionSets::read(value.get("restrictions"), sink);

    Some(ProgramFile {
        organization: string("organization")?,
        program_name: string("programName")?,
        cluster: value.get("cluster")?,
        entries,
        restriction_sets,
    })
}

fn read_entry(entry: &ProgramEntry, catalog: &Catalog, sink: &mut Sink) -> Option<Entry> {
    let RawEntry { key, object: raw, origin } = &entry.raw;
    let pointer = &origin.pointer;
    let builder = raw.get("builder").and_then(Value::as_str);
    let named_instruction = raw.get("instruction").and_then(Value::as_str);
    let composition = raw.get("instructions").is_some();

    if entry.standalone && !raw.contains_key("recipe") && builder.or(named_instruction).is_none() && !composition {
        sink.push(
            Diagnostic::new(Code::MissingKey, pointer, "missing the key `recipe`, `builder` or `instruction`")
                .remedy(Remedy::Json("write the recipe; a document that is one instruction goes in \"instructions\"")),
        );
        return None;
    }

    if raw.contains_key("recipe") {
        return Some(Entry::explicit(&entry.raw));
    }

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
            let bound = slot.as_str().and_then(|text| binding(input, text));
            if bound.is_none() {
                let message = format!("the slot of `{input}` is not `accounts.<name>` or `data.<path>`");
                sink.push(Diagnostic::new(Code::InvalidValue, &format!("{pointer}/inputs/{input}"), message));
            }

            bound
        })
        .collect();
    let optional_inputs = optional_inputs(raw, catalog);
    let calls = composition::calls(raw, pointer, &bindings, &optional_inputs, sink)?;
    let object = |key: &str| raw.get(key).and_then(Value::as_object).cloned().unwrap_or_default();

    Some(Entry {
        pointer: pointer.clone(),
        file: origin.file.clone(),
        key: key.clone(),
        instruction: builder.or(named_instruction).unwrap_or(key).to_owned(),
        builder: builder.is_some(),
        outputs: raw.get("outputs").cloned(),
        optional_inputs,
        bindings: bindings.into_iter().filter(|binding| binding.label.is_none()).collect(),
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
    let idl = if entry.builder { idls.builder() } else { idls.main() };
    let generates = !entry.passed.contains_key("implements")
        && !entry.passed.contains_key("recipe")
        && !entry.builder
        && entry.calls.is_empty();
    let target = idl.and_then(|idl| idl.instruction(&entry.instruction));
    let generated = target.filter(|_| generates).map(|instruction| generated::inputs(instruction, &entry));
    let interface_id = format!("{}/{}.generated.{}", file.organization, file.program_name, camel(&entry.key));
    let written = entry.passed.clone();

    if let Some(inputs) = &generated {
        generated::bind(&mut entry, inputs, &interface_id);
    }

    let implementation = implementation(file, &entry, idls, sink)?;
    let implementation = ResolvedDocument { written: written.keys().cloned().collect(), ..implementation };
    let Some(inputs) = generated else { return Some(vec![implementation]) };

    let display = implementation.value.get("message").and_then(Value::as_str).unwrap_or_default();
    let words = generated::keywords(file.program_name, &entry.instruction, display);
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
    let idl = if entry.builder { idls.builder() } else { idls.main() };
    let lowered = match (entry.passed.contains_key("recipe"), idl) {
        (true, _) => None,
        _ if !entry.calls.is_empty() => {
            Some(Resolved { recipe: composition::recipe(&entry.calls, idls, sink)?, display_text: None })
        }
        (false, Some(idl)) => Some(from_idl(entry, idl, sink)?),
        (false, None) => {
            let diagnostic = Diagnostic::new(Code::MissingKey, &entry.pointer, "missing the key `recipe`");
            sink.push(diagnostic.remedy(Remedy::Json("add an \"idl\" to the program file, or write the recipe")));
            return None;
        }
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
    let single = lowered.is_some() && !entry.builder && entry.calls.is_empty();
    if let (Some(idl), None) = (idl.filter(|_| single), document.get("postConditions")) {
        document.insert("postConditions".into(), serde_json::json!([{ "invokesOnly": [idl.program] }]));
    }

    if document.get("postConditions") == Some(&serde_json::json!([])) {
        document.remove("postConditions");
    }

    document.extend(lowered.map(|resolved| ("recipe".to_owned(), with_outputs(resolved.recipe, &entry.outputs))));
    let layouts: Vec<layout::ProgramLayouts<'_>> =
        idls.all().map(|idl| layout::ProgramLayouts { program: &idl.program, accounts: &idl.accounts }).collect();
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

fn from_idl(entry: &Entry, idl: &Idl, sink: &mut Sink) -> Option<Resolved> {
    let Some(instruction) = idl.instruction(&entry.instruction) else {
        let message = format!("the IDL has no instruction `{}`", entry.instruction);
        let pointer = &entry.pointer;
        sink.push(
            Diagnostic::new(Code::UnresolvedSlot, pointer, message)
                .at_key()
                .remedy(Remedy::Json("fix the name, or remove the key")),
        );
        return None;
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
