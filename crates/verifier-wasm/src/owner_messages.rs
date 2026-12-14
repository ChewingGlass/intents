//! The bytes that a private bunker's owner signs, for `@sdp/intents-verifier`'s `ownerMessages`. A
//! wallet signs no bytes that a service chose.

use base64::Engine as _;
use sdp_intents_bunker_proof::PaddedText;
use sdp_intents_planner::json::from_base58;
use sdp_intents_spec::Address;
use serde_json::{json, Value};

/// `{ "derivation": base64, "spend"?: base64 }`: the derivation message that the owner signs once,
/// and the spend's text padded to its circuit, when the input holds `text`.
pub(crate) fn owner_messages_json_answer(input: &[u8]) -> Value {
    let Some(owner) = owner_of(input) else { return error("the input is `{ \"owner\": base58, \"text\"? }`") };
    let base64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let derivation = base64(&sdp_intents_bunker_text::derivation_message(&owner));
    let text = serde_json::from_slice::<Value>(input).ok().and_then(|input| input.get("text").cloned());

    match text {
        None => json!({ "derivation": derivation }),
        Some(Value::String(text)) => match PaddedText::of(text.as_bytes()) {
            Ok(padded) => json!({ "derivation": derivation, "spend": base64(padded.as_bytes()) }),
            Err(_) => error("the text is longer than a bunker signs"),
        },
        Some(_) => error("`text` is a string"),
    }
}

fn owner_of(input: &[u8]) -> Option<Address> {
    serde_json::from_slice::<Value>(input).ok()?.get("owner")?.as_str().and_then(from_base58)
}

fn error(message: &str) -> Value {
    json!({ "error": { "code": "badOwner", "message": message } })
}

#[cfg(test)]
mod tests {
    use sdp_intents_planner::json::base58;

    use super::*;

    /// A spend's text is padded with spaces to its circuit's size, as the program commits to it.
    #[test]
    fn pads_the_text_to_its_circuit() {
        let owner = base58(&Address([5; 32]));
        let answer = owner_messages_json_answer(json!({ "owner": owner, "text": "hi" }).to_string().as_bytes());
        let spend = base64::engine::general_purpose::STANDARD.decode(answer["spend"].as_str().unwrap()).unwrap();

        assert_eq!(spend.len(), sdp_intents_bunker_proof::SMALL_TEXT);
        assert!(spend.starts_with(b"hi ") && spend.iter().skip(2).all(|byte| *byte == b' '));
        assert!(answer["derivation"].is_string());
    }
}
