//! The words that a person reads: a display, an implementation's message, and the message of each
//! `applies` check and postcondition. A check without a message makes the wallet show the check
//! itself, with program addresses, when no implementation applies.

use serde_json::Value;

use super::model::Interface;
use super::Tree;
use crate::diagnostic::{Code, Diagnostic};

const BASE58: &str = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
const PUNCTUATION: &[char] = &['.', ',', ';', ':', '!', '?'];

/// The literal text of a template, with each placeholder as `x`, so that no placeholder reads as a
/// raw value and a word stays whole at its edges.
fn literal(template: &str) -> String {
    let mut out = String::with_capacity(template.len());
    let mut depth = 0usize;

    for character in template.chars() {
        match character {
            '{' => {
                if depth == 0 {
                    out.push('x');
                }
                depth = depth.saturating_add(1);
            }
            '}' if depth > 0 => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(character),
            _ => {}
        }
    }

    out
}

/// Whether `word` is base58 that decodes to 32 bytes.
pub(super) fn is_address(word: &str) -> bool {
    (32..=44).contains(&word.len()) && bs58::decode(word).into_vec().is_ok_and(|bytes| bytes.len() == 32)
}

fn raw_address(text: &str) -> Option<&str> {
    text.split(|c: char| !BASE58.contains(c)).find(|word| is_address(word))
}

/// A word that is the camelCase name of an input or an output, such as `minOut`.
fn input_key<'n>(text: &str, names: &[&'n str]) -> Option<&'n str> {
    let words: Vec<&str> = text.split(|c: char| !c.is_ascii_alphanumeric()).collect();

    names.iter().copied().find(|name| name.chars().any(|c| c.is_ascii_uppercase()) && words.contains(name))
}

/// Two marks of punctuation with only spaces between them, such as `..` or `, .`.
fn doubled_punctuation(text: &str) -> Option<String> {
    let marks: Vec<(usize, char)> = text.char_indices().filter(|(_, c)| !c.is_whitespace()).collect();

    marks.windows(2).find_map(|pair| match pair {
        [(start, first), (end, second)] if PUNCTUATION.contains(first) && PUNCTUATION.contains(second) => {
            text.get(*start..end.saturating_add(second.len_utf8())).map(str::to_owned)
        }
        _ => None,
    })
}

/// A finding when the text at `pointer` holds something that a person cannot read.
pub(super) fn raw_text_finding(template: &str, pointer: &str, names: &[&str]) -> Option<Diagnostic> {
    let text = literal(template);
    let (message, help) = if let Some(address) = raw_address(&text) {
        (
            format!("the text names the address `{address}` raw"),
            "name it by an input or an account, so the wallet writes its label",
        )
    } else if let Some(key) = input_key(&text, names) {
        (
            format!("the text holds the input key `{key}`"),
            "write the words of the value, such as `minimum out`, or place `{inputs.<name>}`",
        )
    } else {
        let marks = doubled_punctuation(&text)?;
        (format!("the text holds the doubled punctuation `{marks}`"), "keep one mark")
    };

    Some(Diagnostic::new(Code::RawText, pointer, message).help(help))
}

/// The names of an interface's inputs and outputs.
fn names<'v>(interface: &Interface<'v>) -> Vec<&'v str> {
    interface.inputs.iter().map(|input| input.name).chain(interface.outputs.iter().map(|output| output.name)).collect()
}

pub(super) fn interface_findings(interface: &Interface<'_>) -> Vec<Diagnostic> {
    raw_text_finding(interface.display, "/display", &names(interface)).into_iter().collect()
}

/// The findings of an implementation: each `applies` check needs a message, and no text it shows
/// holds a raw value. A document of another kind has none.
pub(super) fn implementation_findings(value: &Value, tree: &Tree<'_>) -> Vec<Diagnostic> {
    if value.get("kind").and_then(Value::as_str) != Some("implementation") {
        return Vec::new();
    }

    let interface = value.get("implements").and_then(Value::as_str).and_then(|range| tree.interface(range));
    let own = value.get("inputs").and_then(Value::as_array).into_iter().flatten();
    let names: Vec<&str> = interface
        .map(names)
        .unwrap_or_default()
        .into_iter()
        .chain(own.filter_map(|input| input.get("name").and_then(Value::as_str)))
        .collect();
    let entries = |key: &str| value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();

    let message =
        value.get("message").and_then(Value::as_str).and_then(|message| raw_text_finding(message, "/message", &names));
    let applies = entries("applies").iter().enumerate().filter_map(|(index, check)| {
        let pointer = format!("/applies/{index}");

        match check.get("message").and_then(Value::as_str) {
            Some(message) => raw_text_finding(message, &format!("{pointer}/message"), &names),
            None => Some(Diagnostic::new(Code::AppliesWithoutMessage, &pointer, "the check has no `message`").help(
                "say what the person must change when it fails, such as `the stake program delegates at least 1 SOL`",
            )),
        }
    });
    let conditions = entries("postConditions").iter().enumerate().filter_map(|(index, condition)| {
        let message = condition.get("message").and_then(Value::as_str)?;

        raw_text_finding(message, &format!("/postConditions/{index}/message"), &names)
    });

    message.into_iter().chain(applies).chain(conditions).collect()
}
