use intents_spec::{AmountUnit, Interface};
use intents_spec::{InputV1, MeasuredOutputV1, OutputV1};
use serde_json::Value;

use super::json::{flag, object, sparse_object, value_type};
use super::names::{AddressTable, Names};
use super::post_condition::post_condition;
use super::{document_name, DecompileError, Organizations};
use crate::envelope::SPEC;
use crate::interface::RANKS;
use crate::reader::name_of;

pub fn decompile_interface(bytes: &[u8], organizations: &Organizations) -> Result<Value, DecompileError> {
    let interface = Interface::parse(bytes)?;
    let names = Names::new(&interface, Vec::new(), AddressTable::Interface(interface.addresses()?))?;

    let suggestions = Some(*interface.suggestions_owner())
        .filter(|owner| *owner != intents_spec::Address::default())
        .map(|owner| {
            let owner = organizations.get(&owner).ok_or(DecompileError::UnknownPublisher(owner))?;

            Ok::<_, DecompileError>(Value::from(format!("{owner}/{}", super::utf8(interface.suggestions_name()?)?)))
        })
        .transpose()?;

    let measured_outputs: Vec<Value> = interface
        .measured_outputs()?
        .iter()
        .zip(&names.measured_outputs)
        .map(|(output, name)| measured_entry(output, name, interface.amount_unit(output.amount_mint()?)?, &names))
        .collect::<Result<_, _>>()?;

    let amounts: Vec<Option<u128>> = (0u8..)
        .zip(interface.literals()?)
        .map(|(index, _)| interface.literal_amount(intents_spec::Index::new(index)).ok())
        .collect();
    let post_conditions: Vec<Value> = interface
        .post_conditions()?
        .iter()
        .map(|condition| post_condition(condition, &names, &amounts))
        .collect::<Result<_, _>>()?;

    let reads = super::sources::reads(&interface, &names, organizations)?;
    let keywords: Vec<Value> = interface
        .keyword_texts()?
        .map(|keyword| Ok::<_, DecompileError>(Value::from(super::utf8(keyword?)?)))
        .collect::<Result<_, _>>()?;

    Ok(sparse_object([
        ("spec", Some(Value::from(SPEC))),
        ("kind", Some(Value::from("interface"))),
        ("id", Some(Value::from(document_name(interface.id(), interface.name()?, organizations)?))),
        ("version", Some(Value::from(interface.id().version.to_string()))),
        ("read", interface.is_read().then_some(Value::Bool(true))),
        ("suggestions", suggestions),
        ("reads", reads),
        ("inputs", Some(Value::Array(inputs(&interface, &names)?))),
        ("outputs", Some(Value::Array(outputs(&interface, &names)?))),
        ("measuredOutputs", super::json::non_empty(measured_outputs)),
        ("display", Some(Value::from(names.template(interface.display()?)?))),
        ("keywords", super::json::non_empty(keywords)),
        ("postConditions", Some(Value::Array(post_conditions))),
    ]))
}

fn inputs(interface: &Interface<'_>, names: &Names<'_>) -> Result<Vec<Value>, DecompileError> {
    interface
        .inputs()?
        .iter()
        .zip(&names.inputs)
        .zip(0u8..)
        .map(|((input, name), index)| {
            let unit = interface.amount_unit(input.amount_mint()?)?;
            let source = super::sources::input_source(interface, index, names)?;
            let kind = interface.input_kind(intents_spec::Index::new(index))?;

            input_entry(input, name, Described { kind, unit, source }, names)
        })
        .collect()
}

fn outputs(interface: &Interface<'_>, names: &Names<'_>) -> Result<Vec<Value>, DecompileError> {
    interface
        .outputs()?
        .iter()
        .zip(&names.outputs)
        .zip(0u8..)
        .map(|((output, name), index)| {
            let unit = interface.amount_unit(interface.output_amount_mint(intents_spec::Index::new(index))?)?;
            let kind = interface.output_kind(intents_spec::Index::new(index))?;
            let output_intent = super::sources::output_intent_source(interface, index)?;

            output_entry(output, name, Described { kind, unit, source: None }, output_intent, names)
        })
        .collect()
}

/// What an input states beside its name and type.
struct Described<'d> {
    kind: Option<&'d str>,
    unit: AmountUnit,
    source: Option<(&'static str, Value)>,
}

fn input_entry(
    input: &InputV1,
    name: &str,
    described: Described<'_>,
    names: &Names<'_>,
) -> Result<Value, DecompileError> {
    let display = amount_display(described.unit, names)?;
    let (source_key, source) = match described.source {
        Some((key, value)) => (key, Some(value)),
        None => ("from", None),
    };
    let mut entry = sparse_object([
        ("name", Some(Value::from(name))),
        ("type", Some(value_type(input.value_type()?))),
        ("signer", flag(input.signer())),
        ("optional", flag(input.optional())),
        ("display", display),
        ("labelKind", described.kind.map(Value::from)),
        ("affects", (!input.affects()).then_some(Value::Bool(false))),
        ("rank", input.rank()?.and_then(|rank| name_of(&RANKS, &rank)).map(Value::from)),
    ]);

    if let (Some(source), Value::Object(map)) = (source, &mut entry) {
        map.insert(source_key.to_owned(), source);
    }

    Ok(entry)
}

fn output_entry(
    output: &OutputV1,
    name: &str,
    described: Described<'_>,
    output_intent: Option<String>,
    names: &Names<'_>,
) -> Result<Value, DecompileError> {
    Ok(sparse_object([
        ("name", Some(Value::from(name))),
        ("type", Some(value_type(output.value_type()?))),
        ("optional", output.optional().then_some(Value::Bool(true))),
        ("display", amount_display(described.unit, names)?),
        ("labelKind", described.kind.map(Value::from)),
        ("from", output_intent.map(Value::from)),
    ]))
}

fn measured_entry(
    output: &MeasuredOutputV1,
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

    Ok(Some(object([("amount", object([(key, Value::from(names.value(value)?))]))])))
}
