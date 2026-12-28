//! What a landed transaction reports for each intent of its plan (`DESIGN.md`, 4.1), for
//! `@intents/verifier`'s `landed`. The input is JSON: `{ transaction, intents }`, where
//! `transaction` is RPC's `getTransaction` answer, and each intent holds base64 `interface`,
//! `implementation`, `intent`, and `outputs`. The caller reads each document from the registry by
//! the intent's ids, so this module trusts only what the caller fetched. Amounts stay in base
//! units, because the module reads no mint.

use serde_json::{json, Value};

use intents_planner::{measured_json, measured_outputs, LandedIntent, LandedTransaction};

/// `{ "intents": [{ outputs, absent }] }`, or `{ "error": { code, message } }`.
pub fn landed_json_answer(input: &[u8]) -> Value {
    match read(input) {
        Ok(intents) => json!({ "intents": intents }),
        Err(message) => json!({ "error": { "code": "badLanded", "message": message } }),
    }
}

/// An intent of the input, with its documents decoded.
struct Documents {
    interface: Vec<u8>,
    implementation: Vec<u8>,
    intent: Vec<u8>,
    outputs: Vec<u8>,
}

fn read(input: &[u8]) -> Result<Vec<Value>, String> {
    let body: Value = serde_json::from_slice(input).map_err(|error| format!("the input is not JSON: {error}"))?;
    let answer = body.get("transaction").ok_or("the input holds no `transaction`")?;
    let transaction = LandedTransaction::read(answer)?;
    let entries = body.get("intents").and_then(Value::as_array).ok_or("the input holds no `intents`")?;
    let intents = entries.iter().map(documents).collect::<Result<Vec<_>, String>>()?;
    let shared = intents.len() > 1;

    intents
        .iter()
        .map(|documents| {
            let intent = LandedIntent {
                interface: &documents.interface,
                implementation: &documents.implementation,
                intent: &documents.intent,
                outputs: &documents.outputs,
                shared,
            };
            let outputs = measured_outputs(&intent, &transaction).map_err(|error| error.to_string())?;

            Ok(measured_json(&outputs, &[]))
        })
        .collect()
}

fn documents(entry: &Value) -> Result<Documents, String> {
    let field = |key: &str| -> Result<Vec<u8>, String> {
        base64(entry.get(key).and_then(Value::as_str).ok_or_else(|| format!("an intent holds no `{key}`"))?)
    };

    Ok(Documents {
        interface: field("interface")?,
        implementation: field("implementation")?,
        intent: field("intent")?,
        outputs: field("outputs")?,
    })
}

fn base64(text: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;

    base64::engine::general_purpose::STANDARD.decode(text).map_err(|error| format!("not base64: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_an_input_without_a_transaction() {
        assert_eq!(landed_json_answer(b"{}")["error"]["code"], "badLanded");
        assert_eq!(landed_json_answer(b"not json")["error"]["code"], "badLanded");
    }
}
