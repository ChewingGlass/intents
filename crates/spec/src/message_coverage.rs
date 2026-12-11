//! The message prints each interface input that can change what the transaction does (`DESIGN.md`,
//! 4.5, rule 2). The text is all that a signer reads, so a postcondition that names an input does
//! not show it. The compiler reports each input that this rule finds, and `publish` refuses an
//! implementation with any.

use crate::wire::AppliesV1;
use crate::{AppliesKind, Interface, Placeholder, RecipeKind, SpecError, Template, ValueRef, ValueSource};

/// The positions of the inputs of `interface` that `message` does not print. An input is exempt
/// when it changes no value (`"affects": false`), when it is a signer, or when one of `applies`
/// fixes it. A read and a flow sign no transaction of their own, so every input of theirs is exempt.
pub fn unprinted_inputs<'a>(
    interface: &Interface<'a>,
    recipe: RecipeKind,
    message: Template<'a>,
    applies: &'a [AppliesV1],
) -> Result<impl Iterator<Item = u8> + 'a, SpecError> {
    let inputs = match interface.is_read() || recipe == RecipeKind::Flow {
        true => &[][..],
        false => interface.inputs()?,
    };

    let printed = move |index: u8| message.placeholders().any(|found| found == Ok(Placeholder::Input(index)));
    let pinned = move |index: u8| {
        applies.iter().any(|check| {
            let fixes =
                check.kind == u8::from(AppliesKind::InputEquals) || check.kind == u8::from(AppliesKind::InputAbsent);

            fixes && ValueRef::try_from(check.value) == Ok(ValueRef { source: ValueSource::Input, index })
        })
    };

    let unprinted = inputs
        .iter()
        .zip(0u8..)
        .filter(move |(input, index)| input.affects() && !input.signer() && !pinned(*index) && !printed(*index));

    Ok(unprinted.map(|(_, index)| index))
}
