use intents_spec::{AmountUnit, Interface, Rank};
use intents_spec::{InputV1, LandedOutputV1, OutputV1};
use serde_json::Value;

use super::json::{flag, object, sparse_object, value_type};
use super::names::{AddressTable, Names};
use super::post_condition::post_condition;
use super::{document_name, DecompileError, Organizations};
use crate::envelope::SPEC;

pub fn decompile_interface(bytes: &[u8], organizations: &Organizations) -> Result<Value, DecompileError> {
    let interface = Interface::parse(bytes)?;
    let names = Names::new(&interface, Vec::new(), AddressTable::Interface(interface.addresses()?))?;

    let inputs: Vec<Value> = interface
        .inputs()?
        .iter()
        .zip(&names.inputs)
        .zip(0u8..)
        .map(|((input, name), index)| {
            let unit = interface.amount_unit(input.amount_mint()?)?;
            let source = super::sources::input_source(&interface, index, &names)?;

            input_entry(
                input,
                name,
                Described { kind: interface.input_kind(intents_spec::Index::new(index))?, unit, source },
                &names,
            )
        })
        .collect::<Result<_, _>>()?;
    let suggestions = Some(*interface.suggestions_owner())
        .filter(|owner| *owner != intents_spec::Address::default())
        .map(|owner| {
            let owner = organizations.get(&owner).ok_or(DecompileError::UnknownPublisher(owner))?;

            Ok::<_, DecompileError>(Value::from(format!("{owner}/{}", super::utf8(interface.suggestions_name()?)?)))
        })
        .transpose()?;

    let outputs: Vec<Value> = interface
        .outputs()?
        .iter()
        .zip(&names.outputs)
        .zip(0u8..)
        .map(|((output, name), index)| {
            let unit = interface.amount_unit(interface.output_amount_mint(intents_spec::Index::new(index))?)?;
            let described =
                Described { kind: interface.output_kind(intents_spec::Index::new(index))?, unit, source: None };
            let output_intent = super::sources::output_intent_source(&interface, index)?;
            let references = output_intent
                .map_or_else(|| super::sources::intent_check(&interface, index), |found| Ok(Some(found)))?;

            output_entry(output, name, described, references, &names)
        })
        .collect::<Result<_, _>>()?;
    let landed: Vec<Value> = interface
        .landed_outputs()?
        .iter()
        .zip(&names.landed)
        .map(|(output, name)| landed_entry(output, name, interface.amount_unit(output.amount_mint()?)?, &names))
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
        ("inputs", Some(Value::Array(inputs))),
        ("outputs", Some(Value::Array(outputs))),
        ("landedOutputs", super::json::non_empty(landed)),
        ("display", Some(Value::from(names.template(interface.display()?)?))),
        ("keywords", super::json::non_empty(keywords)),
        ("postConditions", Some(Value::Array(post_conditions))),
    ]))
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
        ("rank", input.rank()?.map(|rank| Value::from(rank_text(rank)))),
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
    references: Option<super::sources::OutputReferences>,
    names: &Names<'_>,
) -> Result<Value, DecompileError> {
    let named = |key: &str| {
        references
            .as_ref()
            .filter(|references| references.key == key)
            .map(|references| Value::from(references.intent.as_str()))
    };
    let rent_payer = references.as_ref().and_then(|references| references.rent_payer.as_deref()).map(Value::from);

    Ok(sparse_object([
        ("name", Some(Value::from(name))),
        ("type", Some(value_type(output.value_type()?))),
        ("optional", output.optional().then_some(Value::Bool(true))),
        ("display", amount_display(described.unit, names)?),
        ("labelKind", described.kind.map(Value::from)),
        ("from", named("from")),
        ("builds", named("builds")),
        ("rentPayer", rent_payer),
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

    Ok(Some(object([("amount", object([(key, Value::from(names.value(value)?))]))])))
}

fn rank_text(rank: Rank) -> &'static str {
    match rank {
        Rank::Higher => "higher",
        Rank::Lower => "lower",
    }
}
