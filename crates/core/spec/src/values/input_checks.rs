//! The input checks that an interface and an implementation share: the inputs that a read binds,
//! the label kind of each input, and one source for each input.

use crate::values::counts::Counts;
use crate::values::refs::InputTable;
use crate::wire::document::{DocumentView, FixedPart};
use crate::wire::repeat::repeated_after;
use crate::{ImplementationInputKindV1, InputKindV1, InputOrOutput, ReadInputV1, SourcedInputV1, SpecError, ValueRef};

/// Each input of a read is named once by an id part, and each value is a literal or an input of
/// one of `allowed`.
pub(crate) fn check_read_inputs<'a, T: FixedPart>(
    document: &DocumentView<'a, T>,
    counts: Counts,
    inputs: &[ReadInputV1],
    allowed: &[InputTable],
) -> Result<(), SpecError> {
    inputs.iter().enumerate().try_for_each(|(position, input)| {
        let name = document.text(input.name)?;
        let repeated = repeated_after(inputs, position, |input| document.text(input.name));

        if repeated {
            return Err(SpecError::BadIndex);
        }

        check_read_input(counts, name, input.value.get()?, allowed)
    })
}

fn check_read_input(counts: Counts, name: &[u8], value: ValueRef, allowed: &[InputTable]) -> Result<(), SpecError> {
    crate::wire::name::check_id_part(name)?;
    counts.check_value(value)?;

    let fits = match value.input_table() {
        Some(table) => allowed.contains(&table),
        None => value.is_literal(),
    };

    match fits {
        true => Ok(()),
        false => Err(SpecError::BadIndex),
    }
}

/// Each of the `inputs` inputs and `outputs` outputs names one kind at most, as a kind of a labels
/// list spells it.
pub(crate) fn check_input_kinds<'a, T: FixedPart>(
    document: &DocumentView<'a, T>,
    kinds: &[InputKindV1],
    inputs: usize,
    outputs: usize,
) -> Result<(), SpecError> {
    kinds.iter().enumerate().try_for_each(|(position, entry)| {
        let exists = match entry.of.get()? {
            InputOrOutput::Input(input) => usize::from(input) < inputs,
            InputOrOutput::Output(output) => usize::from(output) < outputs,
        };
        let repeated = repeated_after(kinds, position, |entry| entry.of);

        check_kind(document, entry.kind, exists && !repeated)
    })
}

/// Each of the `inputs` implementation inputs names one kind at most.
pub(crate) fn check_implementation_input_kinds<'a, T: FixedPart>(
    document: &DocumentView<'a, T>,
    kinds: &[ImplementationInputKindV1],
    inputs: usize,
) -> Result<(), SpecError> {
    kinds.iter().enumerate().try_for_each(|(position, entry)| {
        let repeated = repeated_after(kinds, position, |entry| entry.input);

        check_kind(document, entry.kind, usize::from(entry.input) < inputs && !repeated)
    })
}

/// The kind is spelled as a kind of a labels list, and `fits` holds.
fn check_kind<'a, T: FixedPart>(
    document: &DocumentView<'a, T>,
    kind: crate::Text,
    fits: bool,
) -> Result<(), SpecError> {
    let text = core::str::from_utf8(document.text(kind)?).map_err(|_| SpecError::BadCode)?;

    match fits && crate::registry::labels::check_kind(text).is_ok() {
        true => Ok(()),
        false => Err(SpecError::BadIndex),
    }
}

/// An input has one source at most.
pub(crate) fn check_one_source_each(sources: &[SourcedInputV1]) -> Result<(), SpecError> {
    let repeated = (0..sources.len()).any(|position| repeated_after(sources, position, |entry| entry.input));

    match repeated {
        true => Err(SpecError::BadIndex),
        false => Ok(()),
    }
}
