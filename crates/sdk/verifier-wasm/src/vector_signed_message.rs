//! The form of the bytes that a Vector owner's wallet signed for a text, for `@intents/verifier`'s
//! `vectorSignedMessage`. A wallet that signs for a Ledger wraps the text in an off-chain message,
//! and Wallet Standard returns those bytes as `signedMessage`.
//!
//! The input is JSON: `{ "owner": base58, "text": string, "signedMessage": base64 }`. The output is
//! `{ "signedForm": .., "hardwareReadable": bool }`, with the form that `signed_form_json` names, or
//! `{ "error": { code, message } }`, whose message names what the wallet signed.

use base64::Engine as _;
use intents_check_call::vector::signed_form_json;
use intents_owner_schemes::offchain::{hardware_wallet_shows, SignedForm};
use intents_planner::json::from_base58;
use serde_json::{json, Value};

pub(crate) fn vector_signed_message_json(input: &[u8]) -> Value {
    match read(input) {
        Ok(value) => value,
        Err(message) => json!({ "error": { "code": "signedMessage", "message": message } }),
    }
}

fn read(input: &[u8]) -> Result<Value, String> {
    let request: Value = serde_json::from_slice(input).map_err(|error| error.to_string())?;
    let field = |name: &str| request.get(name).and_then(Value::as_str).ok_or(format!("the input has no {name}"));
    let owner = from_base58(field("owner")?).ok_or("the owner is not a base58 Ed25519 key")?;
    let text = field("text")?;
    let signed =
        base64::engine::general_purpose::STANDARD.decode(field("signedMessage")?).map_err(|error| error.to_string())?;
    let form = SignedForm::of_signed(&signed, text, &owner.0).map_err(|error| error.to_string())?;

    Ok(json!({ "signedForm": signed_form_json(&form), "hardwareReadable": hardware_wallet_shows(text) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use intents_owner_schemes::offchain::{v0_wire, v1_wire, MessageFormat};
    use intents_planner::json::base58;
    use intents_spec::Address;

    const OWNER: Address = Address([7; 32]);

    fn answer(text: &str, signed: &[u8]) -> Value {
        let input = json!({
            "owner": base58(&OWNER),
            "text": text,
            "signedMessage": base64::engine::general_purpose::STANDARD.encode(signed),
        });

        vector_signed_message_json(input.to_string().as_bytes())
    }

    fn enveloped(wire: &[u8], text: &str) -> Vec<u8> {
        let form = SignedForm::parse(wire).unwrap();

        form.preamble(&OWNER.0, &[text.as_bytes()]).unwrap().message(&[text.as_bytes()])
    }

    #[test]
    fn the_raw_text_and_an_envelope_of_it_read_back_their_form() {
        assert_eq!(
            answer("hi\nthere", b"hi\nthere"),
            json!({ "signedForm": { "kind": "text" }, "hardwareReadable": true })
        );

        let message = enveloped(&v0_wire(&[1; 32], MessageFormat::LimitedUtf8, &[OWNER.0]), "caf\u{e9}");
        let read = answer("caf\u{e9}", &message);
        assert_eq!(read["signedForm"]["kind"], "offchainV0");
        assert_eq!(read["signedForm"]["format"], 1);
        assert_eq!(read["hardwareReadable"], false);

        let v1 = answer("hi", &enveloped(&v1_wire(&[OWNER.0]), "hi"));
        assert_eq!(v1["signedForm"], json!({ "kind": "offchainV1", "signers": [base58(&OWNER)] }));
    }

    #[test]
    fn an_envelope_of_another_text_or_signer_is_refused() {
        let message = enveloped(&v0_wire(&[1; 32], MessageFormat::LimitedUtf8, &[OWNER.0]), "one");
        assert_eq!(answer("other", &message)["error"]["message"], "an off-chain message of another text");

        let other = [&b"\xffsolana offchain"[..], &v1_wire(&[[1; 32]]), b"hi"].concat();
        assert_eq!(answer("hi", &other)["error"]["message"], "an off-chain message that does not name the owner");
        assert_eq!(answer("hi", b"ho")["error"]["code"], "signedMessage");
    }
}
