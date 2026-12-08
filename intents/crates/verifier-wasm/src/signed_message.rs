//! The form of the bytes that an owner's wallet signed for a text, for `@sdp/intents-verifier`'s
//! `ownerSignature`. A wallet that signs for a Ledger wraps the text in an off-chain message, and
//! Wallet Standard returns those bytes as `signedMessage`.
//!
//! The input is JSON: `{ "owner": base58, "text": string, "signedMessage": base64 }`. The output is
//! `{ "signedForm": .., "hardwareReadable": bool }` (`envelope_from_json` names the form's JSON), or
//! `{ "error": { code, message } }`, whose message names what the wallet signed.

use base64::Engine as _;
use sdp_intents_bunker_text::offchain::{hardware_wallet_shows, SignedForm};
use sdp_intents_check_call::bunker::signed_form_json;
use sdp_intents_planner::json::from_base58;
use serde_json::{json, Value};

pub(crate) fn signed_message_json(input: &[u8]) -> Value {
    match read(input) {
        Ok(value) => value,
        Err(message) => json!({ "error": { "code": "signedMessage", "message": message } }),
    }
}

fn read(input: &[u8]) -> Result<Value, String> {
    let request: Value = serde_json::from_slice(input).map_err(|error| error.to_string())?;
    let field = |name: &str| request.get(name).and_then(Value::as_str).ok_or(format!("the input has no {name}"));
    let owner = from_base58(field("owner")?).ok_or("the owner is not a base58 address")?;
    let text = field("text")?;
    let signed =
        base64::engine::general_purpose::STANDARD.decode(field("signedMessage")?).map_err(|error| error.to_string())?;
    let form = SignedForm::of_signed(&signed, text, &owner.0).map_err(|error| error.to_string())?;

    Ok(json!({ "signedForm": signed_form_json(&form), "hardwareReadable": hardware_wallet_shows(text) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdp_intents_bunker_text::offchain::{v0_wire, MessageFormat};
    use sdp_intents_planner::json::base58;
    use sdp_intents_spec::Address;

    const OWNER: Address = Address([7; 32]);

    fn answer(text: &str, signed: &[u8]) -> Value {
        let input = json!({
            "owner": base58(&OWNER),
            "text": text,
            "signedMessage": base64::engine::general_purpose::STANDARD.encode(signed),
        });

        signed_message_json(input.to_string().as_bytes())
    }

    #[test]
    fn the_raw_text_and_an_envelope_of_it_read_back_their_form() {
        assert_eq!(
            answer("hi\nthere", b"hi\nthere"),
            json!({ "signedForm": { "kind": "text" }, "hardwareReadable": true })
        );

        let wire = v0_wire(&[1; 32], MessageFormat::LimitedUtf8, &[OWNER.0]);
        let form = SignedForm::parse(&wire).unwrap();
        let message = form.preamble(&OWNER.0, &[b"caf\xc3\xa9"]).unwrap().message(&[b"caf\xc3\xa9"]);
        let read = answer("caf\u{e9}", &message);

        assert_eq!(read["signedForm"]["kind"], "offchainV0");
        assert_eq!(read["signedForm"]["format"], 1);
        assert_eq!(read["hardwareReadable"], false);
        assert_eq!(answer("other", &message)["error"]["message"], "an off-chain message of another text");
    }
}
