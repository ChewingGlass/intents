//! The generated interface of an entry with no `implements` (design section 3.4).
//!
//! Its inputs are the instruction's data fields that no constant and no `data` value fixes, then
//! the accounts that the IDL cannot derive and the entry does not set. Each input binds its own slot,
//! named in lowerCamel. The entry's `postConditions`, `keywords` and `examples` belong to the
//! interface.

use serde_json::{json, Map, Value};

use super::idl::{FieldType, IdlInstruction};
use super::{camel, Binding, Entry, Slot};

/// The keys of an entry that describe the generated interface rather than its implementation.
const INTERFACE_KEYS: [&str; 3] = ["postConditions", "keywords", "examples"];

/// The address that an example shows for an address input.
const SAMPLE_ADDRESS: &str = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";

pub(super) struct GeneratedInput {
    pub name: String,
    pub value_type: &'static str,
    pub signer: bool,
    pub optional: bool,
    pub slot: Slot,
}

/// The inputs of the generated interface of `entry`.
pub(super) fn inputs(instruction: &IdlInstruction, entry: &Entry) -> Vec<GeneratedInput> {
    let data = instruction
        .data
        .iter()
        .filter(|field| field.constant.is_none() && !entry.data.contains_key(&field.path))
        .filter_map(|field| {
            let (inner, optional) = match &field.field_type {
                FieldType::Option(inner) => (inner.as_ref(), true),
                other @ (FieldType::Integer(_)
                | FieldType::Boolean
                | FieldType::PublicKey
                | FieldType::String
                | FieldType::Utf8Rest
                | FieldType::Borsh
                | FieldType::Enum(_)
                | FieldType::Unsupported(_)) => (other, false),
            };
            let name = camel(&field.path.replace('.', "_"));

            Some(GeneratedInput {
                name,
                value_type: value_type(inner)?,
                signer: false,
                optional,
                slot: Slot::Data(field.path.clone()),
            })
        });
    let accounts = instruction
        .accounts
        .iter()
        .filter(|account| account.default.is_none() && !entry.accounts.contains_key(&account.name))
        .map(|account| GeneratedInput {
            name: camel(&account.name),
            value_type: "address",
            signer: account.signer == Some(true),
            optional: false,
            slot: Slot::Account(account.name.clone()),
        });

    data.chain(accounts).collect()
}

/// The input type of a field, or `None` for a type that the lowering refuses.
fn value_type(field_type: &FieldType) -> Option<&'static str> {
    match field_type {
        FieldType::Integer(encoding) => Some(encoding.trim_end_matches("le")),
        FieldType::Boolean => Some("bool"),
        FieldType::PublicKey => Some("address"),
        FieldType::String | FieldType::Utf8Rest => Some("string"),
        FieldType::Option(_) | FieldType::Borsh | FieldType::Enum(_) | FieldType::Unsupported(_) => None,
    }
}

/// `entry` bound to its generated interface `id`: each input binds its slot, and the interface keys
/// leave the implementation.
pub(super) fn bind(entry: &mut Entry, inputs: &[GeneratedInput], id: &str) {
    let bindings =
        inputs.iter().map(|input| Binding { input: input.name.clone(), slot: input.slot.clone(), label: None });
    entry.bindings.extend(bindings);
    entry.optional_inputs.extend(inputs.iter().filter(|input| input.optional).map(|input| input.name.clone()));
    entry.passed.retain(|key, _| !INTERFACE_KEYS.contains(&key.as_str()));
    entry.passed.insert("implements".into(), Value::from(format!("{id}@^1")));
}

pub(super) struct InterfaceParts<'p> {
    pub id: &'p str,
    pub implementation: &'p str,
    pub version: &'p str,
    pub display: &'p str,
    pub words: Vec<String>,
}

/// The interface document. `entry` is the entry before [`bind`] moved its interface keys out.
pub(super) fn interface(parts: &InterfaceParts<'_>, inputs: &[GeneratedInput], entry: &Map<String, Value>) -> Value {
    let declared: Vec<Value> = inputs
        .iter()
        .map(|input| {
            let flags = [("signer", input.signer), ("optional", input.optional)]
                .into_iter()
                .filter(|(_, set)| *set)
                .map(|(flag, _)| (flag.to_owned(), Value::Bool(true)));
            let named = [
                ("name".to_owned(), Value::from(input.name.clone())),
                ("type".to_owned(), Value::from(input.value_type)),
            ];

            Value::Object(named.into_iter().chain(flags).collect())
        })
        .collect();
    let keywords = entry.get("keywords").cloned().unwrap_or_else(|| json!(parts.words));
    let examples = entry.get("examples").cloned().unwrap_or_else(|| json!([example(parts.display, inputs)]));

    json!({
        "spec": "intents@1",
        "kind": "interface",
        "id": parts.id,
        "version": "1.0.0",
        "index": { "approveNewVersions": false, "approvals": { parts.implementation: [parts.version] } },
        "inputs": declared,
        "outputs": [],
        "display": parts.display,
        "keywords": keywords,
        "postConditions": entry.get("postConditions").cloned().unwrap_or_else(|| json!([])),
        "examples": examples,
    })
}

/// The words of the program and instruction names, in lowercase, each once and never the display's
/// verb: `transferSol` and `transfer_sol` both give `transfer` and `sol`.
pub(super) fn keywords(program_name: &str, instruction: &str, display: &str) -> Vec<String> {
    let verb: String = intents_spec::display_verb(display.as_bytes()).map(char::from).collect();
    let spaced: String = format!("{program_name} {instruction}")
        .chars()
        .flat_map(|character| match character.is_ascii_uppercase() {
            true => vec![' ', character.to_ascii_lowercase()],
            false if character.is_ascii_lowercase() => vec![character],
            false => vec![' '],
        })
        .collect();

    spaced.split_whitespace().fold(Vec::new(), |mut words, word| {
        let fits = word.len() <= 24 && words.len() < intents_spec::limits::KEYWORDS;
        if fits && word != verb && !words.iter().any(|known| known == word) {
            words.push(word.to_owned());
        }

        words
    })
}

/// One example: a sample value of each input, and the display with each value as the sentence shows it.
fn example(display: &str, inputs: &[GeneratedInput]) -> Value {
    let samples: Vec<(&str, &str, &str)> = inputs
        .iter()
        .filter(|input| !input.optional)
        .map(|input| match input.value_type {
            "address" => (input.name.as_str(), SAMPLE_ADDRESS, "9WzD\u{2026}AWWM"),
            "bool" => (input.name.as_str(), "true", "true"),
            "string" => (input.name.as_str(), "hello", "hello"),
            _ => (input.name.as_str(), "1", "1"),
        })
        .collect();
    let sentence = samples
        .iter()
        .fold(display.to_owned(), |text, (name, _, shown)| text.replace(&format!("{{inputs.{name}}}"), shown));
    let values: Map<String, Value> =
        samples.iter().map(|(name, typed, _)| ((*name).to_owned(), Value::from(*typed))).collect();

    json!({ "inputs": values, "sentence": sentence })
}
