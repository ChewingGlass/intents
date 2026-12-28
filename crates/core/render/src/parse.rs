//! Reads a rendered template back into what each placeholder printed. A template that passes
//! `intents_spec::template::unambiguous::check` reads back in one way, so the definitions lint renders
//! sample intents, reads each text back, and compares the values (`DESIGN.md`, 4.1, rule 3).

use alloc::string::String;
use alloc::vec::Vec;

use intents_spec::template::unambiguous::{Slot, ValueSlot};
use intents_spec::{Index, Placeholder, SpecError, Template, TemplatePart};

use crate::ChainedText;

/// What one placeholder printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Printed {
    /// An optional segment that the text leaves out.
    Omitted,
    /// A plain token, such as `none`, `1.5`, `true` or a base58 address.
    Token(String),
    /// Text in quotes, with its escapes removed.
    Quoted(String),
    /// An address with an implementation's name, `<address> ("<label>")`.
    Named {
        address: String,
        label: String,
    },
    /// An input that reads `output`, a measured output of the earlier step at `step`, which counts from 0.
    Chained {
        step: usize,
        output: String,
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
/// placeholder prints, as `intents_spec::template::unambiguous::check` reads it.
pub fn read_template<'t>(
    template: Template<'t>,
    slot: impl Fn(Placeholder) -> Result<Slot, SpecError>,
    text: &str,
) -> Result<Vec<(Placeholder, Printed)>, ReadError> {
    let parts: Vec<TemplatePart<'t>> = template.parts().collect::<Result<_, _>>().map_err(ReadError::Template)?;
    let mismatch = |rest: &str| ReadError::Mismatch(text.len().saturating_sub(rest.len()));
    let mut read = Vec::new();
    let mut rest = text;
    let mut position = 0;

    while let Some(part) = parts.get(position) {
        match *part {
            TemplatePart::Literal(literal) => {
                let literal = core::str::from_utf8(literal).map_err(|_| ReadError::Template(SpecError::BadText))?;
                rest = rest.strip_prefix(literal).ok_or_else(|| mismatch(rest))?
            }
            TemplatePart::OptionalStart => {
                let present = match parts.get(position.saturating_add(1)) {
                    Some(TemplatePart::Literal(start)) => rest.as_bytes().starts_with(start),
                    _ => return Err(ReadError::Template(SpecError::BadText)),
                };

                if !present {
                    let segment = parts.iter().skip(position).take_while(|part| **part != TemplatePart::OptionalEnd);
                    let omitted = segment.filter_map(|part| match part {
                        TemplatePart::Placeholder(placeholder) => Some((*placeholder, Printed::Omitted)),
                        TemplatePart::Literal(_) | TemplatePart::OptionalStart | TemplatePart::OptionalEnd => None,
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
    if let Some(chained) = read_chained(text) {
        return Some(chained);
    }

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

/// `{step <number> <output>}`, as [`crate::ChainedText`] prints it. No other value starts with a brace.
fn read_chained(text: &str) -> Option<(Printed, &str)> {
    let (reference, rest) = text.strip_prefix("{step ")?.split_once('}')?;
    let (number, output) = reference.split_once(' ')?;
    let step = number.parse::<usize>().ok()?.checked_sub(1)?;
    let printed = ChainedText { input: Index::new(0), output, step }.amount().ok()?;

    (text.strip_prefix(printed.as_str()) == Some(rest))
        .then(|| (Printed::Chained { step, output: String::from(output) }, rest))
}

fn read_item(text: &str, address: bool) -> Option<(Printed, &str)> {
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
    let mut out = alloc::vec![0; text.len()];
    let read = crate::printed::read_printed(text.as_bytes(), &mut out)?;
    out.truncate(read.len);
    let read_text = String::from_utf8(out).ok()?;
    let printed = if read.quoted { PrintedText::Quoted(read_text) } else { PrintedText::Token(read_text) };

    Some((printed, text.get(read.consumed..)?))
}

pub use crate::template::{decimal_digits, hex_bytes};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hex_text, printed_text, with_decimals};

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
    fn a_chained_amount_reads_back_to_its_step_and_output() {
        let template = Template::parse(b"send {i0} to {i1}").unwrap();
        let slot = |_: Placeholder| Ok(Slot::Value(ValueSlot::default()));
        let printed = ChainedText { input: Index::new(0), output: "received", step: 11 }.amount().unwrap();
        let read = read_template(template, slot, &alloc::format!("send {printed} to bob")).unwrap();
        assert_eq!(read[0].1, Printed::Chained { step: 11, output: "received".into() });

        for other in ["{step 0 received}", "{step 01 received}", "{step +1 received}", "{step 1}", "{step 1 a b}"] {
            let read = read_template(template, slot, &alloc::format!("send {other} to bob"));
            assert!(read.is_err() || !matches!(read.unwrap()[0].1, Printed::Chained { .. }), "{other}");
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
    fn bytes_read_back_from_their_hex_text() {
        for bytes in [&[][..], &[0], &[0x0a, 0xff, 0x10]] {
            assert_eq!(hex_bytes(&hex_text(bytes)).as_deref(), Some(bytes));
        }

        assert_eq!(hex_bytes("0A"), None);
        assert_eq!(hex_bytes("abc"), None);
    }

    #[test]
    fn a_template_reads_back_each_value() {
        let template = Template::parse(b"send {i0} to {i1}[; memo {i2}]").unwrap();
        let slot = |_: Placeholder| Ok(Slot::Value(ValueSlot::default()));
        let read = read_template(template, slot, r#"send 1.5 to "bob; memo hi""#).unwrap();

        assert_eq!(
            read.into_iter().map(|(_, printed)| printed).collect::<Vec<_>>(),
            [Printed::Token("1.5".into()), Printed::Quoted("bob; memo hi".into()), Printed::Omitted]
        );
    }
}
