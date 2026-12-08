//! Reads a rendered template back into what each placeholder printed. A template that passes
//! `sdp_intents_spec::unambiguous::check` reads back in one way, so the definitions lint renders
//! sample intents, reads each text back, and compares the values (`DESIGN.md`, 4.1, rule 3).

use alloc::string::String;
use alloc::vec::Vec;

use sdp_intents_spec::text::is_token_byte;
use sdp_intents_spec::unambiguous::{Slot, ValueSlot};
use sdp_intents_spec::{Placeholder, SpecError, Template, TemplatePart};

use crate::UNBOUND;

/// What one placeholder printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Printed {
    /// An optional segment that the text leaves out.
    Omitted,
    Unbound,
    /// A plain token, such as `none`, `1.5`, `true` or a base58 address.
    Token(String),
    /// Text in quotes, with its escapes removed.
    Quoted(String),
    /// An address with an implementation's name, `<address> ("<label>")`.
    Named {
        address: String,
        label: String,
    },
    List(Vec<Printed>),
    /// A nested intent's text, with the block's indent removed.
    Block(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    Template(SpecError),
    /// The text differs from the template at this byte.
    Mismatch(usize),
}

/// Each placeholder of `template` with what it printed in `text`, in order. `slot` says how each
/// placeholder prints, as `sdp_intents_spec::unambiguous::check` reads it.
pub fn read_template<'t>(
    template: Template<'t>,
    slot: impl Fn(Placeholder<'_>) -> Result<Slot, SpecError>,
    text: &str,
) -> Result<Vec<(Placeholder<'t>, Printed)>, ReadError> {
    let parts: Vec<TemplatePart<'t>> = template.parts().collect::<Result<_, _>>().map_err(ReadError::Template)?;
    let mismatch = |rest: &str| ReadError::Mismatch(text.len().saturating_sub(rest.len()));
    let mut read = Vec::new();
    let mut rest = text;
    let mut position = 0;

    while let Some(part) = parts.get(position) {
        match *part {
            TemplatePart::Literal(literal) => rest = rest.strip_prefix(literal).ok_or_else(|| mismatch(rest))?,
            TemplatePart::Brace(brace) => rest = rest.strip_prefix(brace).ok_or_else(|| mismatch(rest))?,
            TemplatePart::OptionalStart => {
                let present = match parts.get(position.saturating_add(1)) {
                    Some(TemplatePart::Literal(start)) => rest.starts_with(start),
                    _ => return Err(ReadError::Template(SpecError::BadText)),
                };

                if !present {
                    let segment = parts.iter().skip(position).take_while(|part| **part != TemplatePart::OptionalEnd);
                    let omitted = segment.filter_map(|part| match part {
                        TemplatePart::Placeholder(placeholder) => Some((*placeholder, Printed::Omitted)),
                        TemplatePart::Literal(_)
                        | TemplatePart::Brace(_)
                        | TemplatePart::OptionalStart
                        | TemplatePart::OptionalEnd => None,
                    });
                    read.extend(omitted);
                    position = parts
                        .iter()
                        .skip(position)
                        .position(|part| *part == TemplatePart::OptionalEnd)
                        .map_or(parts.len(), |end| position.saturating_add(end));
                }
            }
            TemplatePart::OptionalEnd => {}
            TemplatePart::Placeholder(placeholder) => {
                let (printed, after) = match slot(placeholder).map_err(ReadError::Template)? {
                    Slot::Block => (read_block(rest).ok_or_else(|| mismatch(rest))?, ""),
                    Slot::Value(value) => read_value(rest, value).ok_or_else(|| mismatch(rest))?,
                };
                read.push((placeholder, printed));
                rest = after;
            }
        }

        position = position.saturating_add(1);
    }

    match rest.is_empty() {
        true => Ok(read),
        false => Err(mismatch(rest)),
    }
}

/// A nested block: a line break, then lines two spaces in, up to the end of the template's text.
fn read_block(text: &str) -> Option<Printed> {
    let block = text.strip_prefix('\n')?;
    let lines = block.split('\n').map(|line| line.strip_prefix("  ")).collect::<Option<Vec<_>>>()?;

    Some(Printed::Block(lines.join("\n")))
}

fn read_value(text: &str, value: ValueSlot) -> Option<(Printed, &str)> {
    let (first, mut rest) = read_item(text, value.address)?;

    if !value.list {
        return Some((first, rest));
    }

    let mut items = alloc::vec![first];

    while let Some(after) = rest.strip_prefix(", ") {
        let (item, next) = read_item(after, value.address)?;
        items.push(item);
        rest = next;
    }

    Some((Printed::List(items), rest))
}

fn read_item(text: &str, address: bool) -> Option<(Printed, &str)> {
    if let Some(rest) = text.strip_prefix(UNBOUND) {
        return Some((Printed::Unbound, rest));
    }

    let (printed, rest) = match read_printed(text)? {
        (PrintedText::Quoted(quoted), rest) => (Printed::Quoted(quoted), rest),
        (PrintedText::Token(token), rest) => (Printed::Token(token), rest),
    };

    match (address, printed, rest.strip_prefix(" (")) {
        (true, Printed::Token(address), Some(name)) => {
            let (PrintedText::Quoted(label), after) = read_printed(name)? else { return None };

            Some((Printed::Named { address, label }, after.strip_prefix(')')?))
        }
        (_, printed, _) => Some((printed, rest)),
    }
}

/// A string or a label as [`crate::printed_text`] prints it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrintedText {
    Token(String),
    Quoted(String),
}

/// The string or label at the start of `text`, as [`crate::printed_text`] or [`crate::quoted`]
/// prints it, and the text after it. A plain token is the longest run of token bytes.
pub fn read_printed(text: &str) -> Option<(PrintedText, &str)> {
    let Some(quoted) = text.strip_prefix('"') else {
        let end = text.bytes().position(|byte| !is_token_byte(byte)).unwrap_or(text.len());
        let (token, rest) = text.split_at_checked(end).filter(|(token, _)| !token.is_empty())?;

        return Some((PrintedText::Token(token.into()), rest));
    };

    let mut unescaped = String::new();
    let mut characters = quoted.char_indices();

    while let Some((at, character)) = characters.next() {
        match character {
            '"' => return Some((PrintedText::Quoted(unescaped), quoted.get(at.saturating_add(1)..)?)),
            '\\' => unescaped.push(characters.next()?.1),
            other => unescaped.push(other),
        }
    }

    None
}

/// The digits in base units that [`crate::with_decimals`] printed as `token`, or `None` for a token
/// that it never prints. So `1.5` with 6 decimals is `1500000`.
pub fn decimal_digits(token: &str, decimals: Option<u8>) -> Option<String> {
    let decimals = usize::from(decimals.unwrap_or(0));
    let canonical = |digits: &str| {
        let all_digits = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());

        all_digits && (digits == "0" || !digits.starts_with('0'))
    };

    let (whole, fraction) = match token.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (token, ""),
    };
    let fraction_fits = fraction.len() <= decimals
        && fraction.bytes().all(|byte| byte.is_ascii_digit())
        && !fraction.ends_with('0')
        && (fraction.is_empty() == !token.contains('.'));

    if !canonical(whole) || !fraction_fits {
        return None;
    }

    let padding = core::iter::repeat_n('0', decimals.saturating_sub(fraction.len()));
    let digits: String = whole.chars().chain(fraction.chars()).chain(padding).collect();
    let trimmed = digits.trim_start_matches('0');

    Some(if trimmed.is_empty() { "0".into() } else { trimmed.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{printed_text, with_decimals};
    use sdp_intents_spec::TemplateScope;

    #[test]
    fn a_printed_text_reads_back_up_to_its_end() {
        for text in ["BONK", "Bonk Inu", r#"a "b" \ c"#, "none", "", "my vault"] {
            let printed = alloc::format!("{}; next", printed_text(text));
            let (read, rest) = read_printed(&printed).unwrap();
            let read = match read {
                PrintedText::Token(token) | PrintedText::Quoted(token) => token,
            };

            assert_eq!((read.as_str(), rest), (text, "; next"));
        }
    }

    #[test]
    fn an_amount_reads_back_to_its_base_units() {
        for (digits, decimals) in [("100000000", 6), ("1500000", 6), ("5", 9), ("0", 4), ("42", 0)] {
            let printed = with_decimals(digits.into(), Some(decimals));

            assert_eq!(decimal_digits(&printed, Some(decimals)).as_deref(), Some(digits), "{printed}");
        }

        assert_eq!(decimal_digits("1.50", Some(6)), None);
        assert_eq!(decimal_digits("01", Some(6)), None);
        assert_eq!(decimal_digits("1.", Some(6)), None);
        assert_eq!(decimal_digits("0.0000001", Some(6)), None);
    }

    #[test]
    fn a_template_reads_back_each_value() {
        let template = Template::parse(b"send {i0} to {i1}[; memo {i2}]", TemplateScope::VALUES).unwrap();
        let slot = |_: Placeholder<'_>| Ok(Slot::Value(ValueSlot::default()));
        let read = read_template(template, slot, r#"send 1.5 to "bob; memo hi""#).unwrap();

        assert_eq!(
            read.into_iter().map(|(_, printed)| printed).collect::<Vec<_>>(),
            [Printed::Token("1.5".into()), Printed::Quoted("bob; memo hi".into()), Printed::Omitted]
        );
    }
}
