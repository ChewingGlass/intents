//! The message prints each interface input that can change what the transaction does (`DESIGN.md`,
//! 4.5, rule 2). The text is all that a signer reads, so a postcondition that names an input does
//! not show it. The compiler reports each input that this rule finds, and `publish` refuses an
//! implementation with any.

use crate::implementation::input_is_checked;
use crate::{AppliesKind, AppliesV1, Index, InputRef, Interface, Placeholder, SpecError, Template};

/// The positions of the inputs of `interface` that `message` does not print. An input is exempt
/// when it changes no value (`"affects": false`), when it is a signer, or when one of `applies`
/// fixes it. A read signs no transaction of its own, so every input of it is exempt.
pub fn unprinted_inputs<'a>(
    interface: &Interface<'a>,
    message: Template<'a>,
    applies: &'a [AppliesV1],
) -> Result<impl Iterator<Item = u8> + 'a, SpecError> {
    let inputs = match interface.is_read() {
        true => &[][..],
        false => interface.inputs()?,
    };

    let printed =
        move |index: u8| message.placeholders().any(|found| found == Ok(Placeholder::Input(Index::new(index))));
    let fixing = &[AppliesKind::InputEquals, AppliesKind::InputAbsent];
    let pinned = move |index: u8| input_is_checked(applies, fixing, InputRef::Interface(Index::new(index)));

    let unprinted = inputs
        .iter()
        .zip(0u8..)
        .filter(move |(input, index)| input.affects() && !input.signer() && !pinned(*index) && !printed(*index));

    Ok(unprinted.map(|(_, index)| index))
}
