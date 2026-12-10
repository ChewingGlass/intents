//! The input checks that an interface and an implementation share: the inputs that a read binds,
//! the label kind of each input, and one source for each input.

use crate::counts::Counts;
use crate::document::Texts;
use crate::refs::InputTable;
use crate::wire::{InputKindV1, InputSourceV1, ReadInputV1, OUTPUT_KIND};
use crate::{SpecError, ValueRef, ValueSource};

/// Each input of a read is named once by an id part, and each value is a literal or an input of
/// one of `allowed`.
pub(crate) fn check_read_inputs<'a>(
    document: &impl Texts<'a>,
    counts: Counts,
    inputs: &[ReadInputV1],
    allowed: &[InputTable],
) -> Result<(), SpecError> {
    inputs.iter().enumerate().try_for_each(|(position, input)| {
        let name = document.text(input.name)?;
        let repeated =
            inputs.iter().skip(position.saturating_add(1)).any(|other| document.text(other.name) == Ok(name));

        if repeated {
            return Err(SpecError::BadIndex);
        }

        check_read_input(counts, name, ValueRef::try_from(input.value)?, allowed)
    })
}

fn check_read_input(counts: Counts, name: &[u8], value: ValueRef, allowed: &[InputTable]) -> Result<(), SpecError> {
    crate::name::check_id_part(name)?;
    counts.check_value(value)?;

    let fits = match value.source.input_table() {
        Some(table) => allowed.contains(&table),
        None => value.source == ValueSource::Literal,
    };

    match fits {
        true => Ok(()),
        false => Err(SpecError::BadIndex),
    }
}

/// Each of the `inputs` inputs and `outputs` outputs names one kind at most, as a kind of a labels
/// list spells it.
pub(crate) fn check_input_kinds<'a>(
    document: &impl Texts<'a>,
    kinds: &[InputKindV1],
    inputs: usize,
    outputs: usize,
) -> Result<(), SpecError> {
    let exists = |entry: u8| match entry & OUTPUT_KIND {
        0 => usize::from(entry) < inputs,
        _ => usize::from(entry & !OUTPUT_KIND) < outputs,
    };

    kinds.iter().enumerate().try_for_each(|(position, entry)| {
        let repeated = kinds.iter().skip(position.saturating_add(1)).any(|other| other.input == entry.input);
        let text = core::str::from_utf8(document.text(entry.kind)?).map_err(|_| SpecError::BadCode)?;

        match exists(entry.input) && !repeated && crate::labels::check_kind(text).is_ok() {
            true => Ok(()),
            false => Err(SpecError::BadIndex),
        }
    })
}

/// An input has one source at most.
pub(crate) fn check_one_source_each(sources: &[InputSourceV1]) -> Result<(), SpecError> {
    let repeated = sources.iter().enumerate().any(|(position, entry)| {
        sources.iter().skip(position.saturating_add(1)).any(|other| other.input == entry.input)
    });

    match repeated {
        true => Err(SpecError::BadIndex),
        false => Ok(()),
    }
}
