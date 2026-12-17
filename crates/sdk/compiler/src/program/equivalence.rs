//! The instructions that a static recipe plans, in a form where two recipes that plan the same
//! instructions for every input are equal: each account reference inlined, names dropped, and each
//! literal as hex. A migrated definition may rename and reorder its accounts, and it must still plan
//! the same programs, accounts by address and role, and data bytes.

use serde_json::{json, Map, Value};

/// The planned instructions of an implementation's recipe, or `None` for a recipe that is not static.
pub fn planned_instructions(implementation: &Value) -> Option<Value> {
    let recipe = implementation.get("recipe")?;
    let table = recipe.get("accounts").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let planner = Planner { table };
    let instructions = recipe.get("instructions")?.as_array()?;

    (recipe.get("kind")? == "static")
        .then(|| Value::Array(instructions.iter().map(|call| planner.call(call)).collect()))
}

struct Planner<'r> {
    table: &'r [Value],
}

impl Planner<'_> {
    fn call(&self, call: &Value) -> Value {
        let accounts: Vec<Value> = call
            .get("accounts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|name| match self.entry(name.as_str().unwrap_or_default()) {
                Some(entry) => json!({
                    "address": self.inline(entry.get("address").unwrap_or(&Value::Null)),
                    "writable": entry.get("writable").and_then(Value::as_bool).unwrap_or(false),
                    "signer": entry.get("signer").and_then(Value::as_bool).unwrap_or(false),
                }),
                None => self.inline(name),
            })
            .collect();
        let data = call.get("data").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();

        json!({
            "program": self.inline(call.get("program").unwrap_or(&Value::Null)),
            "accounts": accounts,
            "data": self.segments(data),
        })
    }

    fn entry(&self, name: &str) -> Option<&Value> {
        self.table.iter().find(|entry| entry.get("name").and_then(Value::as_str) == Some(name))
    }

    /// The value with each `{accounts.<name>}` replaced by that account's address, and each list of
    /// segments in the form of [`Self::segments`].
    fn inline(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => {
                let named = text.strip_prefix("{accounts.").and_then(|rest| rest.strip_suffix('}'));
                match named.and_then(|name| self.entry(name)).and_then(|entry| entry.get("address")) {
                    Some(address) => self.inline(address),
                    None => value.clone(),
                }
            }
            Value::Object(object) => {
                let inlined: Map<String, Value> = object
                    .iter()
                    .map(|(key, inner)| match (key.as_str(), inner.as_array()) {
                        ("seeds", Some(seeds)) => (key.clone(), self.segments(seeds)),
                        _ => (key.clone(), self.inline(inner)),
                    })
                    .collect();

                Value::Object(inlined)
            }
            Value::Array(list) => Value::Array(list.iter().map(|inner| self.inline(inner)).collect()),
            Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
        }
    }

    /// The segments with each literal as hex, and adjacent literals joined.
    fn segments(&self, segments: &[Value]) -> Value {
        let joined = segments.iter().fold(Vec::<PlannedSegment>::new(), |mut joined, segment| {
            let inlined = self.inline(segment);
            match (literal_hex(&inlined), joined.last_mut()) {
                (Some(bytes), Some(PlannedSegment::Literal(open))) => open.push_str(&bytes),
                (Some(bytes), _) => joined.push(PlannedSegment::Literal(bytes)),
                (None, _) => joined.push(PlannedSegment::Value(inlined)),
            }

            joined
        });

        joined
            .into_iter()
            .map(|segment| match segment {
                PlannedSegment::Literal(hex) => json!({ "hex": hex }),
                PlannedSegment::Value(value) => value,
            })
            .collect()
    }
}

enum PlannedSegment {
    Literal(String),
    Value(Value),
}

/// The bytes of a literal segment as hex, or `None` for a segment that is not a literal.
fn literal_hex(segment: &Value) -> Option<String> {
    let value = segment.get("value")?.as_str()?;

    match segment.get("encoding")?.as_str()? {
        "hex" if !value.starts_with('{') => Some(value.to_ascii_lowercase()),
        "utf8" if !value.starts_with('{') => Some(value.bytes().map(|byte| format!("{byte:02x}")).collect()),
        "address" if !value.starts_with('{') => {
            Some(bs58::decode(value).into_vec().ok()?.iter().map(|byte| format!("{byte:02x}")).collect())
        }
        _ => None,
    }
}
