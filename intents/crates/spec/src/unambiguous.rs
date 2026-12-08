//! Why a message template names one value at each placeholder (`DESIGN.md`, 4.5, "Rendering").
//!
//! A message prints each value as a plain token, in quotes, as `none`, as `(set by a later step)`,
//! or as a nested block on its own lines. A token holds only [`is_token_byte`] bytes, so a value
//! ends at the first byte that a token cannot hold. [`check`] refuses a template that puts such a
//! byte, or another value, right after a value. A reader that walks the template from the start then
//! finds where each value ends, so no two sets of values render the same text.

use crate::text::is_token_byte;
use crate::{BaseType, Interface, Placeholder, SpecError, Template, TemplatePart};

/// How a placeholder's value prints in a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// A nested intent: a block on its own lines, indented, so no text on its line follows it.
    Block,
    Value(ValueSlot),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ValueSlot {
    /// The items print joined by `, `.
    pub list: bool,
    /// An address prints an implementation's name after it, as ` ("<label>")`.
    pub address: bool,
    /// An absent value prints `none`, as an empty list does.
    pub optional: bool,
}

impl Slot {
    /// How `placeholder` prints in a message of an implementation of `interface`. `present` tells
    /// whether the implementation requires an input present, so that it never prints `none`.
    pub fn of(
        interface: &Interface<'_>,
        placeholder: Placeholder<'_>,
        present: impl Fn(u8) -> bool,
    ) -> Result<Self, SpecError> {
        let (value_type, optional) = match placeholder {
            Placeholder::Input(index) => {
                let input = interface.inputs()?.get(usize::from(index)).copied().ok_or(SpecError::BadIndex)?;

                (input.value_type()?, input.optional() && !present(index))
            }
            Placeholder::Output(index) => {
                let output = interface.outputs()?.get(usize::from(index)).copied().ok_or(SpecError::BadIndex)?;

                (output.value_type()?, output.optional())
            }
            Placeholder::Payer(_) | Placeholder::Account(_) => {
                return Ok(Self::Value(ValueSlot { address: true, ..ValueSlot::default() }));
            }
            Placeholder::Landed(_) | Placeholder::Event(_) => return Err(SpecError::BadCode),
        };
        let value = |address| Self::Value(ValueSlot { list: value_type.array, address, optional });

        Ok(match value_type.base {
            BaseType::Intent | BaseType::StatedIntent => Self::Block,
            BaseType::Address | BaseType::Mint => value(true),
            BaseType::U8
            | BaseType::U16
            | BaseType::U32
            | BaseType::U64
            | BaseType::U128
            | BaseType::I8
            | BaseType::I16
            | BaseType::I32
            | BaseType::I64
            | BaseType::I128
            | BaseType::Bool
            | BaseType::String
            | BaseType::Bytes => value(false),
        })
    }
}

/// What makes a template ambiguous, at the placeholder or the segment where the walk found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ambiguity {
    /// A value comes right after another value, so the first can run into the second.
    ValuesTouch,
    /// The text after a value starts with a byte that the value's token can hold.
    TokenAfterValue,
    /// A comma comes right after a list, and a comma separates the list's items.
    CommaAfterList,
    /// ` (` comes right after an address, and an implementation's name starts with it.
    NameAfterAddress,
    /// An optional list sits outside a segment, so its absence and an empty list both print `none`.
    AbsentList,
    /// An optional segment does not start with text, or its text also starts what follows it.
    SegmentStart,
    Template(SpecError),
}

/// What the text after a point of a template can start with.
#[derive(Clone, Copy)]
enum Next<'t> {
    Text(&'t str),
    Slot(Slot),
    End,
}

/// Checks that each value of `template` ends where the walk can see it end. `slot` says how each
/// placeholder prints.
pub fn check(
    template: Template<'_>,
    slot: impl Fn(Placeholder<'_>) -> Result<Slot, SpecError>,
) -> Result<(), Ambiguity> {
    let parts = template.parts();
    let mut in_segment = false;

    for (position, part) in parts.clone().enumerate() {
        match part.map_err(Ambiguity::Template)? {
            TemplatePart::Placeholder(placeholder) => match slot(placeholder).map_err(Ambiguity::Template)? {
                Slot::Block => {}
                Slot::Value(value) if value.list && value.optional && !in_segment => {
                    return Err(Ambiguity::AbsentList);
                }
                Slot::Value(value) => after(template, position, &slot, &mut |next| after_value(value, next))?,
            },
            TemplatePart::OptionalStart => {
                in_segment = true;
                let start = match parts.clone().nth(position.saturating_add(1)) {
                    Some(Ok(TemplatePart::Literal(text))) => text,
                    _ => return Err(Ambiguity::SegmentStart),
                };

                after(template, segment_end(template, position)?, &slot, &mut |next| after_segment(start, next))?;
            }
            TemplatePart::OptionalEnd => in_segment = false,
            TemplatePart::Literal(_) | TemplatePart::Brace(_) => {}
        }
    }

    Ok(())
}

fn after_value(value: ValueSlot, next: Next<'_>) -> Result<(), Ambiguity> {
    let text = match next {
        Next::Slot(Slot::Block) | Next::End => return Ok(()),
        Next::Slot(Slot::Value(_)) => return Err(Ambiguity::ValuesTouch),
        Next::Text(text) => text,
    };

    match text.as_bytes() {
        [first, ..] if is_token_byte(*first) => Err(Ambiguity::TokenAfterValue),
        [b',', ..] if value.list => Err(Ambiguity::CommaAfterList),
        [b' ', b'(', ..] if value.address => Err(Ambiguity::NameAfterAddress),
        _ => Ok(()),
    }
}

/// A present segment starts with `start`, so the text after an absent one must differ from it
/// before either ends.
fn after_segment(start: &str, next: Next<'_>) -> Result<(), Ambiguity> {
    let starts_like_a_value =
        start.as_bytes().first().is_none_or(|first| is_token_byte(*first) || matches!(first, b'"' | b'('));

    match next {
        Next::Slot(Slot::Block) | Next::End => Ok(()),
        Next::Slot(Slot::Value(_)) if starts_like_a_value => Err(Ambiguity::SegmentStart),
        Next::Slot(Slot::Value(_)) => Ok(()),
        Next::Text(text) if text.starts_with(start) || start.starts_with(text) => Err(Ambiguity::SegmentStart),
        Next::Text(_) => Ok(()),
    }
}

/// Visits what the text after part `position` can start with. A segment can be present or absent,
/// so the walk visits both its start and what follows it.
fn after(
    template: Template<'_>,
    position: usize,
    slot: &impl Fn(Placeholder<'_>) -> Result<Slot, SpecError>,
    visit: &mut impl FnMut(Next<'_>) -> Result<(), Ambiguity>,
) -> Result<(), Ambiguity> {
    let next = position.saturating_add(1);

    match template.parts().nth(next).transpose().map_err(Ambiguity::Template)? {
        None => visit(Next::End),
        Some(TemplatePart::Literal(text)) => visit(Next::Text(text)),
        Some(TemplatePart::Brace(brace)) => visit(Next::Text(brace_text(brace))),
        Some(TemplatePart::Placeholder(placeholder)) => {
            visit(Next::Slot(slot(placeholder).map_err(Ambiguity::Template)?))
        }
        Some(TemplatePart::OptionalEnd) => after(template, next, slot, visit),
        Some(TemplatePart::OptionalStart) => {
            after(template, next, slot, visit)?;
            after(template, segment_end(template, next)?, slot, visit)
        }
    }
}

/// The position of the `]` that closes the segment that opens at `start`. A segment holds no other.
fn segment_end(template: Template<'_>, start: usize) -> Result<usize, Ambiguity> {
    let closes =
        |(_, part): &(usize, Result<TemplatePart<'_>, SpecError>)| matches!(part, Ok(TemplatePart::OptionalEnd));
    let found = template.parts().enumerate().skip(start).find(closes);

    found.map(|(position, _)| position).ok_or(Ambiguity::Template(SpecError::BadText))
}

fn brace_text(brace: char) -> &'static str {
    match brace {
        '{' => "{",
        '}' => "}",
        '[' => "[",
        _ => "]",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TemplateScope;

    const TEXT: Slot = Slot::Value(ValueSlot { list: false, address: false, optional: false });
    const ADDRESS: Slot = Slot::Value(ValueSlot { list: false, address: true, optional: false });
    const LIST: Slot = Slot::Value(ValueSlot { list: true, address: true, optional: true });

    fn checked(template: &str, slots: &[Slot]) -> Result<(), Ambiguity> {
        let template = Template::parse(template.as_bytes(), TemplateScope::VALUES).unwrap();

        check(template, |placeholder| match placeholder {
            Placeholder::Input(index) => slots.get(usize::from(index)).copied().ok_or(SpecError::BadIndex),
            Placeholder::Output(_)
            | Placeholder::Payer(_)
            | Placeholder::Account(_)
            | Placeholder::Landed(_)
            | Placeholder::Event(_) => Err(SpecError::BadIndex),
        })
    }

    #[test]
    fn a_value_ends_where_its_token_ends() {
        assert_eq!(checked("transfer {i0} from {i1} to {i2}[; memo {i3}]", &[TEXT, ADDRESS, ADDRESS, TEXT]), Ok(()));
        assert_eq!(checked("coin {i0} ({i1}) at {i2}", &[TEXT, TEXT, ADDRESS]), Ok(()));
        assert_eq!(checked("{i0}{i1}", &[TEXT, TEXT]), Err(Ambiguity::ValuesTouch));
        assert_eq!(checked("{i0}.5", &[TEXT]), Err(Ambiguity::TokenAfterValue));
        assert_eq!(checked("to {i0} (bob)", &[ADDRESS]), Err(Ambiguity::NameAfterAddress));
    }

    #[test]
    fn a_segment_starts_with_text_that_nothing_after_it_starts_with() {
        let segments = "as {i0}[, expiry {i1}][, rent cap {i2} lamports]";
        assert_eq!(checked(segments, &[ADDRESS, TEXT, TEXT]), Ok(()));
        assert_eq!(checked("as {i0}[, x {i1}], x", &[ADDRESS, TEXT]), Err(Ambiguity::SegmentStart));
        assert_eq!(checked("as {i0} [{i1}]", &[ADDRESS, TEXT]), Err(Ambiguity::SegmentStart));
        assert_eq!(checked("as {i0}[, x {i1}]{i2}", &[ADDRESS, TEXT, TEXT]), Err(Ambiguity::ValuesTouch));
    }

    #[test]
    fn an_optional_list_prints_only_in_a_segment() {
        assert_eq!(checked("forget {i0}", &[LIST]), Err(Ambiguity::AbsentList));
        assert_eq!(checked("forget[ {i0}]", &[LIST]), Ok(()));
        assert_eq!(
            checked("forget {i0}, now", &[Slot::Value(ValueSlot { optional: false, ..ValueSlot::default() })]),
            Ok(())
        );
        assert_eq!(
            checked("forget {i0}, now", &[Slot::Value(ValueSlot { list: true, ..ValueSlot::default() })]),
            Err(Ambiguity::CommaAfterList)
        );
    }
}
