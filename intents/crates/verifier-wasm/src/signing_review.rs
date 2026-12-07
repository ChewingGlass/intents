use base64::Engine as _;
use sdp_intents_planner::json::base58;
use serde_json::{json, Value};

use crate::owner_review::{text, Review};
use crate::verification::{decode_message, DecodedMessage};
use crate::Input;

pub(crate) fn signing_review_json(bytes: &[u8]) -> Value {
    match review(bytes) {
        Ok(Review::Fetch(addresses)) => json!({ "fetch": addresses.iter().map(base58).collect::<Vec<_>>() }),
        Ok(Review::Done(reviewed)) => json!({ "reviewed": reviewed }),
        Err(message) => json!({ "error": { "code": "signingReview", "message": message } }),
    }
}

fn review(bytes: &[u8]) -> Result<Review, String> {
    let mut input = Input::parse(bytes).map_err(|error| error.to_string())?;
    let request: Value = serde_json::from_slice(&input.message).map_err(|error| error.to_string())?;
    input.message = base64::engine::general_purpose::STANDARD
        .decode(text(&request, "message")?)
        .map_err(|error| error.to_string())?;
    let decoded = match decode_message(&input).map_err(|error| error.to_string())? {
        DecodedMessage::Fetch(addresses) => return Ok(Review::Fetch(addresses)),
        DecodedMessage::Transaction(decoded) => decoded,
    };

    match text(&request, "kind")? {
        "registry" => crate::registry_review::review(&input, &decoded, &request),
        "registration" | "settings" => crate::operation_review::review(&input, &decoded, &request),
        _ => Err("the transaction review kind is unknown".to_owned()),
    }
}
