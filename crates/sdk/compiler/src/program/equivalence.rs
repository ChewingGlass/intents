//! The instructions that a recipe plans, in a form where two recipes that plan the same
//! instructions for every input are equal: each account reference inlined, names dropped, each
//! literal as hex, and each `borsh` reference to a scalar input in the encoding of its type, which
//! writes the same bytes. A migrated definition may rename and reorder its accounts, and it must
//! still plan the same programs, accounts by address and role, and data bytes.
//!
//! A `program` recipe plans the call of its builder program, with the table as its accounts.

use intents_spec::BaseType;
use serde_json::{json, Map, Value};

use crate::catalog::Catalog;
use crate::encoding::Shape;
use crate::id::IdRange;
use crate::implementation::segments::fitting;
use crate::scope::Field;

/// The planned instructions of an implementation's recipe, or `None` for a recipe that is not
/// `static` or `program`. The catalog gives the shapes of the implemented interface's inputs.
pub fn planned_instructions(implementation: &Value, catalog: &Catalog) -> Option<Value> {
    let recipe = implementation.get("recipe")?;
    let table = recipe.get("accounts").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let range = implementation.get("implements").and_then(Value::as_str).and_then(|text| IdRange::parse(text).ok());
    let interface = range.and_then(|range| catalog.interface(&range));
    let shapes = interface.map(|interface| interface.schema.inputs.as_slice()).unwrap_or_default();
    let planner = Planner { table, shapes };

    let calls = match recipe.get("kind")?.as_str()? {
        "static" => recipe.get("instructions")?.as_array()?.clone(),
        "program" => {
            let names: Vec<Value> = table.iter().filter_map(|entry| entry.get("name").cloned()).collect();
            vec![json!({ "program": recipe.get("program")?, "accounts": names, "data": recipe.get("data")? })]
        }
        _ => return None,
    };

    Some(Value::Array(calls.iter().map(|call| planner.call(call)).collect()))
}

struct Planner<'r> {
    table: &'r [Value],
    shapes: &'r [Field],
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

    /// The segments with each literal as hex, adjacent literals joined, and each encoding canonical.
    fn segments(&self, segments: &[Value]) -> Value {
        let joined = segments.iter().fold(Vec::<PlannedSegment>::new(), |mut joined, segment| {
            let inlined = self.canonical(self.inline(segment));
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

    /// A `borsh` reference to a scalar input that is not a string, in the encoding of its type.
    fn canonical(&self, mut segment: Value) -> Value {
        let text = segment.get("value").and_then(Value::as_str);
        let input = text.and_then(|text| text.strip_prefix("{inputs.")?.strip_suffix('}'));
        let field = input.and_then(|name| self.shapes.iter().find(|field| field.name == name));
        let scalar = field.map(|field| field.shape).filter(|shape| is_scalar(*shape));

        let borsh = segment.get("encoding").and_then(Value::as_str) == Some("borsh");
        if let (Some(shape), true, Some(object)) = (scalar, borsh, segment.as_object_mut()) {
            object.insert("encoding".into(), Value::from(fitting(shape)));
        }

        segment
    }
}

/// Whether `borsh` writes a value of `shape` as the encoding of its type does.
fn is_scalar(shape: Shape) -> bool {
    !shape.optional && !shape.value_type.array && shape.value_type.base != BaseType::String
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
