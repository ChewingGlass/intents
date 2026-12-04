use sdp_intents_spec::wire::{InputV1, LandedOutputV1, OutputV1};
use sdp_intents_spec::{AmountUnit, Interface, ValueSource};
use serde_json::Value;

use super::json::{flag, object, sparse_object, value_type};
use super::names::Names;
use super::post_condition::post_condition;
use super::{document_name, DecompileError, Organizations};
use crate::interface::Parts;

pub fn decompile_interface(bytes: &[u8], organizations: &Organizations) -> Result<Value, DecompileError> {
    let interface = Interface::parse(bytes)?;
    let names = Names::new(&interface, Vec::new(), interface.addresses()?)?;

    if !interface.literals()?.is_empty() {
        return Err(DecompileError::Unrepresentable("a literals table"));
    }

    let inputs: Vec<Value> = interface
        .inputs()?
        .iter()
        .zip(&names.inputs)
        .zip(0u8..)
        .map(|((input, name), index)| {
            let unit = interface.amount_unit(input.amount_mint()?)?;

            input_entry(input, name, interface.input_kind(index)?, unit, &names)
        })
        .collect::<Result<_, _>>()?;
    let suggestions = interface
        .suggestions()?
        .filter(|suggestions| suggestions.owner != sdp_intents_spec::Address::default())
        .map(|suggestions| {
            let owner =
                organizations.get(&suggestions.owner).ok_or(DecompileError::UnknownPublisher(suggestions.owner))?;

            Ok::<_, DecompileError>(Value::from(format!("{owner}/{}", super::utf8(interface.text(suggestions.name)?)?)))
        })
        .transpose()?;

    let outputs: Vec<Value> = interface
        .outputs()?
        .iter()
        .zip(&names.outputs)
        .zip(0u8..)
        .map(|((output, name), index)| {
            output_entry(output, name, interface.amount_unit(interface.output_amount_mint(index)?)?, &names)
        })
        .collect::<Result<_, _>>()?;
    let landed: Vec<Value> = interface
        .landed_outputs()?
        .iter()
        .zip(&names.landed)
        .map(|(output, name)| landed_entry(output, name, interface.amount_unit(output.amount_mint()?)?, &names))
        .collect::<Result<_, _>>()?;
    let displays_outputs = (0u8..)
        .take(outputs.len())
        .map(|index| interface.output_amount_mint(index).map(|mint| mint.source != ValueSource::None))
        .collect::<Result<Vec<_>, _>>()?
        .contains(&true);

    let post_conditions: Vec<Value> = interface
        .post_conditions()?
        .iter()
        .map(|condition| post_condition(condition, interface.post_condition_message(condition)?, &names))
        .collect::<Result<_, _>>()?;

    let spec =
        Parts { displays_outputs, lands: !landed.is_empty(), suggests: interface.suggestions()?.is_some() }.spec();

    Ok(sparse_object([
        ("spec", Some(Value::from(spec))),
        ("kind", Some(Value::from("interface"))),
        ("id", Some(Value::from(document_name(interface.id(), interface.name()?, organizations)?))),
        ("version", Some(Value::from(interface.id().version.to_string()))),
        ("read", interface.is_read().then_some(Value::Bool(true))),
        ("settlement", interface.settles_later().then(|| Value::from("async"))),
        ("suggestions", suggestions),
        ("inputs", Some(Value::Array(inputs))),
        ("outputs", Some(Value::Array(outputs))),
        ("landedOutputs", super::json::non_empty(landed)),
        ("display", Some(Value::from(names.template(interface.display()?)?))),
        ("postConditions", Some(Value::Array(post_conditions))),
    ]))
}

fn input_entry(
    input: &InputV1,
    name: &str,
    kind: Option<&str>,
    unit: AmountUnit,
    names: &Names<'_>,
) -> Result<Value, DecompileError> {
    let display = amount_display(unit, names)?;

    Ok(sparse_object([
        ("name", Some(Value::from(name))),
        ("type", Some(value_type(input.value_type()?))),
        ("signer", flag(input.signer())),
        ("optional", flag(input.optional())),
        ("display", display),
        ("labelKind", kind.map(Value::from)),
    ]))
}

fn output_entry(output: &OutputV1, name: &str, unit: AmountUnit, names: &Names<'_>) -> Result<Value, DecompileError> {
    Ok(sparse_object([
        ("name", Some(Value::from(name))),
        ("type", Some(value_type(output.value_type()?))),
        ("display", amount_display(unit, names)?),
    ]))
}

fn landed_entry(
    output: &LandedOutputV1,
    name: &str,
    unit: AmountUnit,
    names: &Names<'_>,
) -> Result<Value, DecompileError> {
    Ok(sparse_object([
        ("name", Some(Value::from(name))),
        ("type", Some(value_type(output.value_type()?))),
        ("display", amount_display(unit, names)?),
    ]))
}

/// `{ "amount": { "mint": "{inputs.mint}" } }` or `{ "amount": { "decimals": "{inputs.decimals}" } }`, or
/// `None` with no display.
fn amount_display(unit: AmountUnit, names: &Names<'_>) -> Result<Option<Value>, DecompileError> {
    let (key, value) = match unit {
        AmountUnit::None => return Ok(None),
        AmountUnit::Mint(mint) => ("mint", mint),
        AmountUnit::Decimals(decimals) => ("decimals", decimals),
    };

    Ok(Some(object([("amount", object([(key, Value::from(names.reference(value)?))]))])))
}
