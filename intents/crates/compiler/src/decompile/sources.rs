//! An interface's reads and input sources as JSON (`DESIGN.md`, 4.21).

use serde_json::{Map, Value};

use sdp_intents_spec::{InputSource, Interface, SpecError, ValueRef, ValueSource, ValueType};

use super::intent::input_value;
use super::json::{object, utf8};
use super::names::Names;
use super::{document_name, DecompileError, Organizations};

/// `"reads": [{ "name", "interface", "inputs" }]`, or `None` when the interface states none.
pub(super) fn reads(
    interface: &Interface<'_>,
    names: &Names<'_>,
    organizations: &Organizations,
) -> Result<Option<Value>, DecompileError> {
    let reads = interface.reads()?;

    if reads.is_empty() {
        return Ok(None);
    }

    let entries = reads.iter().map(|read| {
        let id = &read.interface.id;
        let name = document_name(id, interface.text(read.interface.name)?, organizations)?;
        let inputs = interface
            .read_inputs(read)?
            .iter()
            .map(|input| {
                let value = bound_value(interface, input.value.try_into()?, names)?;

                Ok((utf8(interface.text(input.name)?)?.to_owned(), value))
            })
            .collect::<Result<Map<String, Value>, DecompileError>>()?;

        Ok(object([
            ("name", Value::from(utf8(interface.text(read.name)?)?)),
            ("interface", Value::from(format!("{name}@^{}", lowest_range(id.version)))),
            ("inputs", Value::Object(inputs)),
        ]))
    });

    Ok(Some(Value::Array(entries.collect::<Result<_, DecompileError>>()?)))
}

/// A caret range from its lowest version, such as `1` for 1.0.0 and `1.2` for 1.2.0.
fn lowest_range(version: sdp_intents_spec::wire::SemverV1) -> String {
    match (version.minor.get(), version.patch.get()) {
        (0, 0) => version.major.get().to_string(),
        (minor, 0) => format!("{}.{minor}", version.major.get()),
        _ => version.to_string(),
    }
}

/// The key and the value of input `input`'s source: `from`, `default`, or `new`.
pub(super) fn input_source(
    interface: &Interface<'_>,
    input: u8,
    names: &Names<'_>,
) -> Result<Option<(&'static str, Value)>, DecompileError> {
    let Some(source) = interface.input_source(input)? else { return Ok(None) };

    Ok(Some(match source {
        InputSource::New => ("new", Value::Bool(true)),
        InputSource::Default(value) => ("default", bound_value(interface, value, names)?),
        InputSource::From { read, output } => {
            let read = interface.reads()?.get(usize::from(read)).ok_or(SpecError::BadIndex)?;
            let read_name = utf8(interface.text(read.name)?)?;
            let output = utf8(interface.text(output)?)?;

            ("from", Value::from(format!("{{reads.{read_name}.outputs.{output}}}")))
        }
    }))
}

/// The outputs that an `intent` output names: the read outputs that fill its witness, as
/// `{reads.<read>.outputs.<output>}` under `from`, or a read's own outputs that state what it builds,
/// as `{outputs.<output>}` under `builds`.
pub(super) struct OutputReferences {
    pub(super) key: &'static str,
    pub(super) intent: String,
    pub(super) rent_payer: String,
}

pub(super) fn witness_source(
    interface: &Interface<'_>,
    output: u8,
) -> Result<Option<OutputReferences>, DecompileError> {
    let Some(source) = interface.witness_source(output)? else { return Ok(None) };
    let read = interface.reads()?.get(usize::from(source.read)).ok_or(SpecError::BadIndex)?;
    let read_name = utf8(interface.text(read.name)?)?;
    let reference =
        |name| Ok::<_, DecompileError>(format!("{{reads.{read_name}.outputs.{}}}", utf8(interface.text(name)?)?));

    Ok(Some(OutputReferences {
        key: "from",
        intent: reference(source.intent)?,
        rent_payer: reference(source.rent_payer)?,
    }))
}

pub(super) fn intent_check(interface: &Interface<'_>, output: u8) -> Result<Option<OutputReferences>, DecompileError> {
    let Some(check) = interface.intent_check(output)? else { return Ok(None) };
    let outputs = interface.outputs()?;
    let reference = |index: u8| {
        let output = outputs.get(usize::from(index)).ok_or(SpecError::BadIndex)?;

        Ok::<_, DecompileError>(format!("{{outputs.{}}}", utf8(interface.text(output.name)?)?))
    };

    Ok(Some(OutputReferences {
        key: "builds",
        intent: reference(check.builds)?,
        rent_payer: reference(check.rent_payer)?,
    }))
}

/// An input's reference, or a literal as JSON writes it.
fn bound_value(interface: &Interface<'_>, value: ValueRef, names: &Names<'_>) -> Result<Value, DecompileError> {
    match value.source {
        ValueSource::Literal => {
            let literal = interface.literals()?.get(usize::from(value.index)).ok_or(SpecError::BadIndex)?;

            input_value(interface.text(literal.bytes)?, ValueType::try_from(literal.value_type)?, false)
        }
        ValueSource::None
        | ValueSource::Input
        | ValueSource::Output
        | ValueSource::Payer
        | ValueSource::Account
        | ValueSource::Address
        | ValueSource::Bumps
        | ValueSource::StepOutput
        | ValueSource::StepFact
        | ValueSource::IntentInterface
        | ValueSource::IntentImplementation
        | ValueSource::ImplementationInput
        | ValueSource::StatedBuild => names.reference(value).map(Value::from),
    }
}
