//! Post conditions, which interfaces and implementations write the same way. An amount that names a
//! literal is the literal's decimal.

use intents_spec::layout::ImplementationAddresses;
use intents_spec::wire::PostConditionV1;
use intents_spec::{Range, SpecError, ValueRef};
use serde_json::{Map, Value};

use super::json::object;
use super::names::Names;
use super::DecompileError;
use crate::encoding::base58;
use crate::post_condition::{check_values, Check, CHECKS};

/// `amounts` holds each literal of the document as an amount, or `None` for a literal of another type.
pub(super) fn post_condition(
    condition: &PostConditionV1,
    names: &Names<'_>,
    amounts: &[Option<u128>],
) -> Result<Value, DecompileError> {
    let check = condition.decode()?;
    let form = CHECKS.iter().find(|form| form.kind == check.kind()).ok_or(SpecError::BadCode)?;

    let body = match check.invokes_only() {
        Some(programs) => program_list(programs, names)?,
        None => arguments(&check, form, names, amounts)?,
    };

    Ok(object([(form.key, body)]))
}

fn arguments(
    check: &intents_spec::Check<ValueRef, ValueRef>,
    form: &Check,
    names: &Names<'_>,
    amounts: &[Option<u128>],
) -> Result<Value, DecompileError> {
    let entries: Map<String, Value> = form
        .args
        .iter()
        .zip(check_values(check))
        .map(|(arg, value)| {
            let value = match value {
                ValueRef::Literal(literal) => amount(amounts, literal.into())?,
                ValueRef::ImplementationLiteral(literal) => amount(amounts, literal.into())?,
                ValueRef::None(_)
                | ValueRef::Input(_)
                | ValueRef::Output(_)
                | ValueRef::Payer(_)
                | ValueRef::Account(_)
                | ValueRef::Address(_)
                | ValueRef::ImplementationAddress(_)
                | ValueRef::Bumps(_)
                | ValueRef::IntentInterface(_)
                | ValueRef::IntentImplementation(_)
                | ValueRef::ImplementationInput(_)
                | ValueRef::StatedBuild(_) => names.value(value)?,
            };

            Ok((arg.key.to_owned(), Value::from(value)))
        })
        .collect::<Result<_, DecompileError>>()?;

    Ok(Value::Object(entries))
}

fn program_list(programs: Range<ImplementationAddresses>, names: &Names<'_>) -> Result<Value, DecompileError> {
    let first = usize::from(programs.first());
    let end = first.saturating_add(usize::from(programs.count()));
    let programs = names.implementation_addresses()?.get(first..end).ok_or(SpecError::OutOfBounds)?;

    Ok(Value::Array(programs.iter().map(|program| Value::from(base58(program))).collect()))
}

fn amount(amounts: &[Option<u128>], literal: usize) -> Result<String, SpecError> {
    Ok(amounts.get(literal).copied().flatten().ok_or(SpecError::BadCode)?.to_string())
}
