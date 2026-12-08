//! The JSON of a signed form, as a request carries it beside the owner's signature. Keys and the
//! application domain are base58. A request without it signed the raw text.
//!
//! ```text
//! { "kind": "text" }
//! { "kind": "offchainV0", "applicationDomain": "...", "format": 0 | 1 | 2, "signers": ["..."] }
//! { "kind": "offchainV1", "signers": ["..."] }
//! ```

use sdp_intents_bunker_text::offchain::{v0_wire, v1_wire, MessageFormat, SignedForm};
use sdp_intents_planner::json::{base58, from_base58};
use sdp_intents_spec::Address;
use serde_json::{json, Value};

/// The wire of the form that `json` names. [`SignedForm::parse`] checks it.
pub fn envelope_from_json(json: Option<&Value>) -> Result<Vec<u8>, String> {
    let Some(json) = json.filter(|json| !json.is_null()) else { return Ok(Vec::new()) };
    let kind = json.get("kind").and_then(Value::as_str).ok_or("signedForm has no kind")?;

    match kind {
        "text" => Ok(Vec::new()),
        "offchainV0" => {
            let domain = json.get("applicationDomain").and_then(Value::as_str).and_then(from_base58);
            let domain = domain.ok_or("signedForm.applicationDomain is not 32 base58 bytes")?;
            let format = json.get("format").and_then(Value::as_u64).and_then(|format| u8::try_from(format).ok());
            let format = MessageFormat::try_from(format.ok_or("signedForm.format is not a byte")?)
                .map_err(|error| error.to_string())?;

            Ok(v0_wire(&domain.0, format, &signers(json)?))
        }
        "offchainV1" => Ok(v1_wire(&signers(json)?)),
        other => Err(format!("signedForm names the unknown kind {other}")),
    }
}

fn signers(json: &Value) -> Result<Vec<[u8; 32]>, String> {
    let signers = json.get("signers").and_then(Value::as_array).ok_or("signedForm has no signers")?;

    signers
        .iter()
        .map(|signer| signer.as_str().and_then(from_base58).map(|address| address.0))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| "signedForm.signers holds a value that is not a base58 address".to_owned())
}

pub fn signed_form_json(form: &SignedForm<'_>) -> Value {
    let keys = |keys: &[[u8; 32]]| keys.iter().map(|key| base58(&Address(*key))).collect::<Vec<_>>();

    match form {
        SignedForm::Text => json!({ "kind": "text" }),
        SignedForm::OffchainV0(header) => json!({
            "kind": "offchainV0",
            "applicationDomain": base58(&Address(*header.application_domain())),
            "format": u8::from(header.format()),
            "signers": keys(header.signers().keys()),
        }),
        SignedForm::OffchainV1(header) => json!({ "kind": "offchainV1", "signers": keys(header.signers().keys()) }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_form_round_trips_through_its_json() {
        let wires =
            [Vec::new(), v0_wire(&[3; 32], MessageFormat::LimitedUtf8, &[[7; 32]]), v1_wire(&[[1; 32], [7; 32]])];

        for wire in wires {
            let form = SignedForm::parse(&wire).unwrap();

            assert_eq!(envelope_from_json(Some(&signed_form_json(&form))).unwrap(), wire);
        }

        assert_eq!(envelope_from_json(None).unwrap(), Vec::<u8>::new());
        assert!(envelope_from_json(Some(&json!({ "kind": "offchainV2" }))).is_err());
        assert!(envelope_from_json(Some(&json!({ "kind": "offchainV0", "format": 0, "signers": [] }))).is_err());
    }
}
