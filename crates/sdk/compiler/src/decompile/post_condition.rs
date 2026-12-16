//! Post conditions, which interfaces and implementations write the same way. An amount that names a
//! literal is the literal's decimal.

use intents_spec::layout::Addresses;
use intents_spec::wire::{PostConditionV1, ValueRefV1};
use intents_spec::Range;
use intents_spec::{CheckKind, SpecError, ValueRef, ValueSource};
use serde_json::{Map, Value};

use super::json::object;
use super::names::Names;
use super::DecompileError;
use crate::encoding::base58;
use crate::post_condition::{Check, Slot, CHECKS};

/// `amounts` holds each literal of the document as an amount, or `None` for a literal of another type.
pub(super) fn post_condition(
    condition: &PostConditionV1,
    names: &Names<'_>,
    amounts: &[Option<u128>],
) -> Result<Value, DecompileError> {
    let kind = CheckKind::try_from(condition.check)?;
    let form = CHECKS.iter().find(|form| form.kind == kind).ok_or(SpecError::BadCode)?;

    let body = match condition.decode()?.invokes_only() {
        Some(programs) => program_list(programs, names)?,
        None => arguments(condition, form, names, amounts)?,
    };

    Ok(object([(form.key, body)]))
}

fn arguments(
    condition: &PostConditionV1,
    form: &Check,
    names: &Names<'_>,
    amounts: &[Option<u128>],
) -> Result<Value, DecompileError> {
    let argument = |slot: Slot| -> Result<ValueRefV1, DecompileError> {
        match slot {
            Slot::Arg(index) => condition.args.get(index).copied().ok_or(DecompileError::Spec(SpecError::BadIndex)),
            Slot::Delegate => Ok(condition.delegate()),
        }
    };

    let entries: Map<String, Value> = form
        .args
        .iter()
        .map(|arg| {
            let value = ValueRef::try_from(argument(arg.slot)?)?;
            let value = match value.source {
                ValueSource::Literal => {
                    let amount = amounts.get(usize::from(value.index)).copied().flatten();

                    amount.ok_or(SpecError::BadCode)?.to_string()
                }
                ValueSource::None
                | ValueSource::Input
                | ValueSource::Output
                | ValueSource::Payer
                | ValueSource::Account
                | ValueSource::Address
                | ValueSource::Bumps
                | ValueSource::IntentInterface
                | ValueSource::IntentImplementation
                | ValueSource::ImplementationInput
                | ValueSource::StatedBuild => names.value(value)?,
            };

            Ok((arg.key.to_owned(), Value::from(value)))
        })
        .collect::<Result<_, DecompileError>>()?;

    Ok(Value::Object(entries))
}

fn program_list(programs: Range<Addresses>, names: &Names<'_>) -> Result<Value, DecompileError> {
    let first = usize::from(programs.first());
    let end = first.saturating_add(usize::from(programs.count()));
    let programs = names.addresses.get(first..end).ok_or(SpecError::OutOfBounds)?;

    Ok(Value::Array(programs.iter().map(|program| Value::from(base58(program))).collect()))
}
