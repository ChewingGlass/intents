//! Compares the outputs that a builder writes with the outputs that its interface document declares.
//! Only tests use it, through the `pin` feature.

#![allow(clippy::panic, clippy::indexing_slicing, reason = "a document that the pin cannot read fails the test")]

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::{OutputField, Wire};

/// Panics unless `fields` are the outputs of `interface`, such as `solana.org/multisig.approve`,
/// with the same names, the same wire forms and the same order.
pub fn assert_outputs<'f>(fields: impl IntoIterator<Item = &'f OutputField>, interface: &str) {
    assert_eq!(written_outputs(fields), declared_outputs(interface), "the outputs of {interface}");
}

/// The outputs of the interface document of `interface`, as `name: wire`.
fn declared_outputs(interface: &str) -> Vec<String> {
    let (organization, name) = interface.split_once('/').unwrap_or_else(|| panic!("{interface} has no organization"));
    let path = format!(
        "{}/../../../definitions/{organization}/compiled/interfaces/{}.json",
        env!("CARGO_MANIFEST_DIR"),
        name.replace('.', "/")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let document: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"));
    let outputs = document["outputs"].as_array().unwrap_or_else(|| panic!("{path} declares no outputs"));
    let read = document["read"].as_bool() == Some(true);

    outputs
        .iter()
        .map(|output| {
            let wire = declared_wire(&output["type"], read);
            let wire = match output["optional"].as_bool() == Some(true) {
                true => format!("option<{wire}>"),
                false => wire,
            };

            format!("{}: {wire}", output["name"].as_str().unwrap_or_default())
        })
        .collect()
}

/// `fields` as `name: wire`, with each name in the camel case of a document.
fn written_outputs<'f>(fields: impl IntoIterator<Item = &'f OutputField>) -> Vec<String> {
    fields.into_iter().map(|field| format!("{}: {}", camel_case(field.name), wire_name(&field.wire))).collect()
}

/// An `intent` output is the 32 bytes of `intents_engine::intent_output`, except in a read, where it is
/// the intent's document as `bytes`.
fn declared_wire(value_type: &serde_json::Value, read: bool) -> String {
    match (value_type.as_str(), value_type["array"].as_str()) {
        (Some("intent"), _) if read => String::from("bytes"),
        (Some("address" | "mint" | "intent"), _) => String::from("key"),
        (Some(base), _) => String::from(base),
        (None, Some(item)) => format!("array<{}>", declared_wire(&serde_json::Value::from(item), read)),
        (None, None) => panic!("an output type that the pin does not know: {value_type}"),
    }
}

fn wire_name(wire: &Wire) -> String {
    match wire {
        Wire::U8 => String::from("u8"),
        Wire::U16 => String::from("u16"),
        Wire::U32 => String::from("u32"),
        Wire::U64 => String::from("u64"),
        Wire::U128 => String::from("u128"),
        Wire::Bool => String::from("bool"),
        Wire::Key => String::from("key"),
        Wire::String => String::from("string"),
        Wire::Bytes => String::from("bytes"),
        Wire::Array { item } => format!("array<{}>", wire_name(item)),
        Wire::Optional { value } => format!("option<{}>", wire_name(value)),
    }
}

fn camel_case(name: &str) -> String {
    let mut words = name.split('_');
    let first = words.next().unwrap_or_default();
    let rest = words.map(|word| {
        let mut letters = word.chars();
        let head = letters.next().map(|head| head.to_ascii_uppercase());

        head.into_iter().chain(letters).collect::<String>()
    });

    core::iter::once(String::from(first)).chain(rest).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snake_case_name_is_camel_case_in_a_document() {
        assert_eq!(camel_case("next_transaction_index"), "nextTransactionIndex");
        assert_eq!(camel_case("vault"), "vault");
    }

    #[test]
    fn an_optional_output_reads_as_an_option() {
        assert_eq!(
            declared_outputs("solana.org/multisig.approve"),
            ["transaction: key", "expiresAt: option<u64>", "rentCap: option<u64>"]
        );
    }
}
