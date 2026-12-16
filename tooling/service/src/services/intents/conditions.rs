//! The condition of a flow's outcome (`DESIGN.md`, 4.19), bound: each reference becomes its value,
//! which is also what a `wait` returns as `until`.

use serde_json::{Map, Value};

use crate::error::ServiceError;
use crate::intents::flow::Bindings;

/// A condition with values in place of references, and its rendered message.
pub struct Bound {
    pub kind: String,
    pub body: Value,
    pub message: Option<String>,
}

impl Bound {
    pub fn new(condition: &Map<String, Value>, bindings: &Bindings<'_>) -> Result<Self, ServiceError> {
        let (kind, body) = condition
            .iter()
            .find(|(key, _)| key.as_str() != "message")
            .ok_or_else(|| ServiceError::refused("flow", "a condition names no kind"))?;
        let message = condition.get("message").and_then(Value::as_str).map(|template| bindings.render(template));

        Ok(Self { kind: kind.clone(), body: bindings.bind(body)?, message })
    }

    /// `{ "<kind>": <bound body> }`, which a `wait` returns as `until`.
    pub fn json(&self) -> Value {
        Value::Object(Map::from_iter([(self.kind.clone(), self.body.clone())]))
    }
}
