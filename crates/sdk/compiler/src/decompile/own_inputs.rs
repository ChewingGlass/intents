//! An implementation's own inputs and the inputs of its read bindings, as JSON writes
//! them.

use intents_spec::{Implementation, InputSource, ValueSource, ValueType};
use serde_json::{Map, Value};

use super::implementation::caret;
use super::json::{object, sparse_object, utf8, value_type};
use super::names::Names;
use super::{document_name, DecompileError, Organizations};

/// `"inputs": [{ "name": "pool", "type": "address", "optional": true, "from": "{reads.route.outputs.pool}" }]`.
pub(super) fn own_inputs(view: &Implementation<'_>, names: &Names<'_>) -> Result<Vec<Value>, DecompileError> {
    let read_name = |read: u8| -> Result<&str, DecompileError> {
        let binding = view.read_bindings()?.get(usize::from(read)).ok_or(intents_spec::SpecError::BadIndex)?;

        utf8(view.text(binding.read)?)
    };

    view.implementation_inputs()?
        .iter()
        .zip(&names.implementation_inputs)
        .zip(0u8..)
        .map(|((input, name), index)| {
            let from = match view.implementation_input_source(index)? {
                Some(InputSource::From { read, output, .. }) => Some(Value::from(format!(
                    "{{reads.{}.outputs.{}}}",
                    read_name(read.into())?,
                    utf8(view.text(output)?)?
                ))),
                Some(InputSource::Default { .. } | InputSource::New(_)) => {
                    return Err(DecompileError::Unrepresentable("an implementation input with a default or `new`"))
                }
                None => None,
            };

            Ok(sparse_object([
                ("name", Some(Value::from(name.as_str()))),
                ("type", Some(value_type(input.value_type()?))),
                ("optional", Some(Value::Bool(true))),
                ("labelKind", view.implementation_input_kind(index)?.map(Value::from)),
                ("from", from),
            ]))
        })
        .collect()
}

/// `"reads"`: each binding as its range, or as `{ "implementation", "inputs" }` when it binds inputs.
pub(super) fn read_bindings(
    view: &Implementation<'_>,
    names: &Names<'_>,
    organizations: &Organizations,
) -> Result<Vec<(String, Value)>, DecompileError> {
    view.read_bindings()?
        .iter()
        .map(|binding| {
            let read = utf8(view.text(binding.read)?)?.to_owned();
            let implementation = &binding.implementation;
            let id = document_name(&implementation.id, view.text(implementation.name)?, organizations)?;
            let range = Value::from(format!("{id}@^{}", caret(implementation.id.version)));
            let inputs = view
                .read_inputs(binding)?
                .iter()
                .map(|input| {
                    let value = intents_spec::ValueRef::try_from(input.value)?;

                    Ok((utf8(view.text(input.name)?)?.to_owned(), bound_value(view, value, names)?))
                })
                .collect::<Result<Map<String, Value>, DecompileError>>()?;

            Ok(match inputs.is_empty() {
                true => (read, range),
                false => (read, object([("implementation", range), ("inputs", Value::Object(inputs))])),
            })
        })
        .collect()
}

/// An input's reference, or a literal as JSON writes it.
fn bound_value(
    view: &Implementation<'_>,
    value: intents_spec::ValueRef,
    names: &Names<'_>,
) -> Result<Value, DecompileError> {
    if value.source != ValueSource::Literal {
        return Ok(Value::from(names.reference(value)?));
    }

    let literal = view.literals()?.get(usize::from(value.index)).ok_or(intents_spec::SpecError::BadIndex)?;

    super::intent::input_value(view.text(literal.bytes)?, ValueType::try_from(literal.value_type)?, false)
}
