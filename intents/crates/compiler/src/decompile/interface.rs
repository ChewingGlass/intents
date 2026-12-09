use sdp_intents_spec::wire::{InputV1, LandedOutputV1, OutputV1, PoolRefV1, GUARANTEES_MINOR};
use sdp_intents_spec::{AmountUnit, Interface, Rank, ValueSource};
use serde_json::Value;

use super::json::{flag, object, sparse_object, value_type};
use super::names::Names;
use super::post_condition::post_condition;
use super::{document_name, DecompileError, Organizations};
use crate::interface::Parts;

pub fn decompile_interface(bytes: &[u8], organizations: &Organizations) -> Result<Value, DecompileError> {
    let interface = Interface::parse(bytes)?;
    let names = Names::new(&interface, Vec::new(), interface.addresses()?)?;

    let inputs: Vec<Value> = interface
        .inputs()?
        .iter()
        .zip(&names.inputs)
        .zip(0u8..)
        .map(|((input, name), index)| {
            let unit = interface.amount_unit(input.amount_mint()?)?;
            let source = super::sources::input_source(&interface, index, &names)?;

            input_entry(input, name, Described { kind: interface.input_kind(index)?, unit, source }, &names)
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
            let unit = interface.amount_unit(interface.output_amount_mint(index)?)?;
            let described = Described { kind: interface.output_kind(index)?, unit, source: None };
            let witness = super::sources::witness_source(&interface, index)?;
            let references =
                witness.map_or_else(|| super::sources::intent_check(&interface, index), |found| Ok(Some(found)))?;

            output_entry(output, name, described, references, &names)
        })
        .collect::<Result<_, _>>()?;
    let landed: Vec<Value> = interface
        .landed_outputs()?
        .iter()
        .zip(&names.landed)
        .map(|(output, name)| landed_entry(output, name, interface.amount_unit(output.amount_mint()?)?, &names))
        .collect::<Result<_, _>>()?;

    let post_conditions: Vec<Value> = interface
        .post_conditions()?
        .iter()
        .map(|condition| {
            let message = (condition.message != PoolRefV1::default())
                .then(|| interface.post_condition_message(condition))
                .transpose()?;

            post_condition(condition, message, &names)
        })
        .collect::<Result<_, _>>()?;

    let reads = super::sources::reads(&interface, &names, organizations)?;
    let keywords: Vec<Value> = interface
        .keywords()?
        .map(|keyword| Ok::<_, DecompileError>(Value::from(super::utf8(keyword?)?)))
        .collect::<Result<_, _>>()?;
    let spec = parts(&interface)?.spec();

    Ok(sparse_object([
        ("spec", Some(Value::from(spec))),
        ("kind", Some(Value::from("interface"))),
        ("id", Some(Value::from(document_name(interface.id(), interface.name()?, organizations)?))),
        ("version", Some(Value::from(interface.id().version.to_string()))),
        ("read", interface.is_read().then_some(Value::Bool(true))),
        ("settlement", interface.settles_later().then(|| Value::from("async"))),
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

/// The parts that the interface holds, which name the lowest spec version that holds them.
fn parts(interface: &Interface<'_>) -> Result<Parts, DecompileError> {
    let displays_outputs = (0u8..)
        .take(interface.outputs()?.len())
        .map(|index| interface.output_amount_mint(index).map(|mint| mint.source != ValueSource::None))
        .collect::<Result<Vec<_>, _>>()?
        .contains(&true);
    let sources = !interface.reads()?.is_empty()
        || !interface.input_sources()?.is_empty()
        || interface.inputs()?.iter().any(|input| !input.affects());

    Ok(Parts {
        latest: interface.spec_minor() >= sdp_intents_spec::wire::INPUT_RANK_MINOR,
        optional_outputs: interface.outputs()?.iter().any(sdp_intents_spec::wire::OutputV1::optional),
        checked: !interface.intent_checks()?.is_empty(),
        nested: interface.spec_minor() >= sdp_intents_spec::wire::NESTED_MINOR,
        guarantees: interface.spec_minor() >= GUARANTEES_MINOR,
        displays_outputs,
        lands: !interface.landed_outputs()?.is_empty(),
        suggests: interface.suggestions()?.is_some(),
        sources,
    })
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
    let rent_payer = references.as_ref().map(|references| Value::from(references.rent_payer.as_str()));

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
