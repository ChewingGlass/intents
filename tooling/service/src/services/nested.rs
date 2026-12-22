//! Stated intents in a plan request (`DESIGN.md`, 4.7). A stated intent is an input whose value is
//! an intent: `{ "interface", "implementation", "inputs" }`. Its documents load with the request's.
//! A stated intent's amounts are in base units.

use serde_json::Value;

use intents_compiler::IdRange;

use crate::error::ServiceError;
use crate::registry::IntentReference;

/// The documents that an intent's stated intents name.
pub fn references(intent: &Value, position: usize) -> Result<Vec<IntentReference>, ServiceError> {
    let inputs = intent.get("inputs").and_then(Value::as_object).into_iter().flat_map(|inputs| inputs.values());
    let stated = inputs.filter(|value| value.get("interface").is_some() && value.get("implementation").is_some());

    stated.map(|nested| reference(nested, position)).collect()
}

fn reference(nested: &Value, position: usize) -> Result<IntentReference, ServiceError> {
    let range = |key: &str| {
        let text = nested.get(key).and_then(Value::as_str).ok_or_else(|| {
            ServiceError::invalid_request(format!("a stated intent of intent {position} has no `{key}`"))
        })?;

        IdRange::parse(text).map_err(|reason| ServiceError::invalid_request(format!("intent {position}: {reason}")))
    };

    Ok(IntentReference {
        interface: range("interface")?,
        implementation: range("implementation")?,
        allow_unapproved: false,
    })
}
