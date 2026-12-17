//! Nested intents in a plan request (`DESIGN.md`, 4.7). A stated intent is an input whose value is
//! an intent: `{ "interface", "implementation", "inputs", "options" }`. An output intent is the intent that
//! an intent output's accounts hold, in the intent's `output_intents` list, with the account that pays its
//! rent: `{ "interface", "implementation", "inputs", "options", "rentPayer" }`. Their documents load
//! with the request's. A nested intent's amounts are in base units.

use serde_json::{json, Value};

use intents_client::json::from_base58;
use intents_compiler::{Catalog, IdRange};
use intents_spec::Address;

use crate::error::ServiceError;
use crate::registry::IntentReference;

/// An output intent compiled against the request's catalog.
pub struct CompiledOutputIntent {
    pub interface: Vec<u8>,
    pub implementation: Vec<u8>,
    pub intent: Vec<u8>,
    pub rent_payer: Address,
}

impl CompiledOutputIntent {
    pub(crate) fn as_output_intent(&self) -> intents_planner::OutputIntent<'_> {
        intents_planner::OutputIntent {
            interface: &self.interface,
            implementation: &self.implementation,
            intent: &self.intent,
            rent_payer: self.rent_payer,
        }
    }
}

/// The documents that an intent's stated intents and output intents name.
pub fn references(intent: &Value, position: usize) -> Result<Vec<IntentReference>, ServiceError> {
    let inputs = intent.get("inputs").and_then(Value::as_object).into_iter().flat_map(|inputs| inputs.values());
    let stated = inputs.filter(|value| value.get("interface").is_some() && value.get("implementation").is_some());
    let output_intents = intent.get("outputIntents").and_then(Value::as_array).into_iter().flatten();

    stated.chain(output_intents).map(|nested| reference(nested, position)).collect()
}

fn reference(nested: &Value, position: usize) -> Result<IntentReference, ServiceError> {
    let range = |key: &str| {
        let text = nested.get(key).and_then(Value::as_str).ok_or_else(|| {
            ServiceError::invalid_request(format!("a nested intent of intent {position} has no `{key}`"))
        })?;

        IdRange::parse(text).map_err(|reason| ServiceError::invalid_request(format!("intent {position}: {reason}")))
    };

    Ok(IntentReference {
        interface: range("interface")?,
        implementation: range("implementation")?,
        allow_unapproved: false,
    })
}

/// Takes each intent's `output_intents` out of the request, which the plan's compiler does not read, in
/// the order of the intents.
pub fn take_output_intents(request: &mut Value) -> Vec<Vec<Value>> {
    let intents = request.get_mut("intents").and_then(Value::as_array_mut).into_iter().flatten();

    intents
        .map(|intent| match intent.as_object_mut().and_then(|intent| intent.remove("outputIntents")) {
            Some(Value::Array(output_intents)) => output_intents,
            _ => Vec::new(),
        })
        .collect()
}

/// Compiles each output intent as an intent of its own.
pub fn compile_output_intents(
    catalog: &Catalog,
    output_intents: &[Value],
) -> Result<Vec<CompiledOutputIntent>, ServiceError> {
    output_intents
        .iter()
        .map(|output_intent| {
            let rent_payer =
                output_intent.get("rentPayer").and_then(Value::as_str).and_then(from_base58).ok_or_else(|| {
                    ServiceError::invalid_request("an output intent needs `rentPayer`, the account that pays its rent")
                })?;
            let text = json!({
                "spec": "intents@1",
                "kind": "intent",
                "interface": output_intent.get("interface"),
                "implementation": output_intent.get("implementation"),
                "inputs": output_intent.get("inputs"),
                "options": output_intent.get("options").cloned().unwrap_or_else(|| json!({})),
            })
            .to_string();
            let compiled = catalog.compile_intent(&text).map_err(|report| ServiceError::compile(&report, &text))?;

            Ok(CompiledOutputIntent {
                interface: compiled.interface.bytes.clone(),
                implementation: compiled.implementation.bytes.clone(),
                intent: compiled.bytes,
                rent_payer,
            })
        })
        .collect()
}
