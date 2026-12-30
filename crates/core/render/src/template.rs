//! Renders a compiled template, such as `Send {i3} {i2} to {i1}`, in one of two columns.
//!
//! The message names an asset by its mint address or SOL, or by a label (`names.rs`).

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use intents_engine::Chain;
use intents_spec::registry::labels::reads_as_own_label;
use intents_spec::template::text::signable_value;
use intents_spec::template::Parts;
use intents_spec::values::mint::NATIVE_MINT;
use intents_spec::{Address, BaseType, Placeholder, Template, TemplatePart};

use crate::chained::ChainedText;
use crate::values::{OutputValues, Typed, Value, Values, UNMEASURED_OUTPUT};
use crate::RenderError;

/// Room for the values of a template beyond its own bytes, so that most renders allocate once.
const RENDER_SLACK: usize = 160;
/// The digits of `u128::MAX`.
const U128_DIGITS: usize = 39;
/// The longest amount text: a leading zero, the point, and 255 decimals.
const AMOUNT_TEXT: usize = 257;
const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// The signed text. A string or a book label that is not a plain token prints in quotes.
    Message,
    Display,
}

/// `text` as a message prints it: a plain token as it is, and any other text in quotes.
pub fn printed_text(text: &str) -> String {
    match intents_spec::template::text::is_plain_token(text.as_bytes()) {
        true => text.to_owned(),
        false => quoted(text),
    }
}

/// `text` in quotes, with `"` and `\` escaped, so that the quotes end where the text ends.
pub fn quoted(text: &str) -> String {
    let mut out = alloc::vec![0; text.len().saturating_mul(2).saturating_add(2)];
    let len = crate::printed::write_quoted(text.as_bytes(), &mut out).unwrap_or(0);
    out.truncate(len);

    String::from_utf8(out).unwrap_or_default()
}

impl<C: Chain> Values<'_, '_, C> {
    /// The template with each placeholder's value. [`Template::parts`] refuses literal text that a
    /// signer must not read, and a placeholder that the template's place cannot name. An optional
    /// segment prints only when a value that it names is present. In a message, a nested intent is
    /// a block on its own lines, indented, and the text after it starts a new line.
    pub fn render(&self, template: Template<'_>, column: Column) -> Result<String, RenderError> {
        let mut out = Vec::with_capacity(template.as_bytes().len().saturating_add(RENDER_SLACK));
        self.render_into(template, column, &mut out)?;

        String::from_utf8(out).map_err(|_| RenderError::UnsafeText)
    }

    /// [`Self::render`] at the end of `out`. A scan of an optional segment finds whether it names a
    /// present value before the segment prints, so no segment waits in a buffer of its own.
    pub fn render_into(&self, template: Template<'_>, column: Column, out: &mut Vec<u8>) -> Result<(), RenderError> {
        let mut parts = template.parts();
        let mut after_block = false;

        while let Some(part) = parts.next() {
            match part.map_err(|_| RenderError::BadTemplate)? {
                TemplatePart::OptionalStart if !self.names_a_present_value(parts.clone())? => {
                    parts.by_ref().find(|part| matches!(part, Ok(TemplatePart::OptionalEnd)));
                }
                TemplatePart::OptionalStart | TemplatePart::OptionalEnd => {}
                TemplatePart::Literal(text) => {
                    line_break_after_block(&mut after_block, out);
                    out.extend_from_slice(text);
                }
                TemplatePart::Placeholder(placeholder) if self.unmeasured(placeholder) => {
                    line_break_after_block(&mut after_block, out);
                    out.extend_from_slice(UNMEASURED_OUTPUT);
                }
                TemplatePart::Placeholder(placeholder) => {
                    let typed = self.typed(placeholder)?;
                    refuse_own_label_text(placeholder, &typed, column)?;

                    if let Some(block) = nested_block(&typed, column) {
                        push_block(block, out);
                        after_block = true;
                        continue;
                    }

                    line_break_after_block(&mut after_block, out);

                    match self.chained_placeholder(placeholder) {
                        Some(chained) => out.extend_from_slice(chained.amount()?.as_bytes()),
                        None => self.write_placeholder(&typed, column, out)?,
                    }
                }
            }
        }

        Ok(())
    }

    /// Whether a placeholder of the segment that `parts` is in names a present value.
    fn names_a_present_value(&self, parts: Parts<'_>) -> Result<bool, RenderError> {
        for part in parts {
            match part.map_err(|_| RenderError::BadTemplate)? {
                TemplatePart::OptionalEnd => return Ok(false),
                TemplatePart::Placeholder(placeholder) if self.unmeasured(placeholder) => return Ok(true),
                TemplatePart::Placeholder(placeholder) if !matches!(self.typed(placeholder)?.value, Value::Absent) => {
                    return Ok(true);
                }
                TemplatePart::Placeholder(_) | TemplatePart::Literal(_) | TemplatePart::OptionalStart => {}
            }
        }

        Ok(false)
    }

    fn typed(&self, placeholder: Placeholder) -> Result<Typed<'_>, RenderError> {
        match placeholder {
            Placeholder::Input(index) => self.input(index),
            Placeholder::ImplementationInput(index) => self.implementation_input(index),
            Placeholder::Output(index) => self.output(index),
        }
    }

    fn unmeasured(&self, placeholder: Placeholder) -> bool {
        matches!((placeholder, self.outputs), (Placeholder::Output(_), OutputValues::Unmeasured))
    }

    fn chained_placeholder(&self, placeholder: Placeholder) -> Option<&ChainedText<'_>> {
        match placeholder {
            Placeholder::Input(index) => self.chained_input(index),
            Placeholder::ImplementationInput(_) | Placeholder::Output(_) => None,
        }
    }

    fn write_placeholder(&self, typed: &Typed<'_>, column: Column, out: &mut Vec<u8>) -> Result<(), RenderError> {
        match (&typed.value, typed.base) {
            (Value::List(items), BaseType::Address | BaseType::Mint) => {
                write_list(items, column, out, |item, out| self.write_named_value(item, typed, column, out))
            }
            (value, _) => self.write_named_value(value, typed, column, out),
        }
    }
}

/// A string input that reads as an own label prints the same bytes as one, such as `"my vault"`, so a
/// message refuses it. An output comes from the builder, not from the person who signs.
#[inline]
fn refuse_own_label_text(placeholder: Placeholder, typed: &Typed<'_>, column: Column) -> Result<(), RenderError> {
    let input = matches!(placeholder, Placeholder::Input(_) | Placeholder::ImplementationInput(_));
    if typed.base != BaseType::String || !input || column != Column::Message {
        return Ok(());
    }

    let values = match &typed.value {
        Value::List(items) => items.as_slice(),
        value @ (Value::Absent
        | Value::Unsigned(_)
        | Value::Signed(_)
        | Value::Bool(_)
        | Value::Address(_)
        | Value::Text(_)
        | Value::Bytes(_)) => core::slice::from_ref(value),
    };
    let own = values.iter().any(|value| matches!(value, Value::Text(text) if reads_as_own_label(text)));

    match own {
        true => Err(RenderError::OwnLabelText),
        false => Ok(()),
    }
}

/// A nested intent's text in a message, which prints as a block on its own lines. A display names it
/// inline.
fn nested_block<'t>(typed: &Typed<'t>, column: Column) -> Option<&'t str> {
    let nested = matches!(typed.base, BaseType::Intent | BaseType::StatedIntent);
    let message = column == Column::Message;

    match typed.value {
        Value::Text(text) if nested && message => Some(text),
        Value::Absent
        | Value::Unsigned(_)
        | Value::Signed(_)
        | Value::Bool(_)
        | Value::Address(_)
        | Value::Text(_)
        | Value::Bytes(_)
        | Value::List(_) => None,
    }
}

/// The block on the next line, each line two spaces in. A value holds no line break, so an indented
/// line comes only from a nested block.
fn push_block(block: &str, out: &mut Vec<u8>) {
    for line in block.split('\n') {
        out.extend_from_slice(b"\n  ");
        out.extend_from_slice(line.as_bytes());
    }
}

/// After a nested block, the next text starts a new line.
#[inline]
fn line_break_after_block(after_block: &mut bool, out: &mut Vec<u8>) {
    if core::mem::take(after_block) {
        out.push(b'\n');
    }
}

impl<C: Chain> Values<'_, '_, C> {
    fn write_named_value(
        &self,
        value: &Value<'_>,
        typed: &Typed<'_>,
        column: Column,
        out: &mut Vec<u8>,
    ) -> Result<(), RenderError> {
        if let (Value::Address(address), BaseType::Address | BaseType::Mint) = (value, typed.base) {
            if let Some(named) = self.named(address, column) {
                out.extend_from_slice(named.as_bytes());

                return Ok(());
            }
        }

        write_value(value, typed.base, typed.decimals, column, out)
    }
}

#[cfg(test)]
fn render_value(
    value: &Value<'_>,
    base: BaseType,
    decimals: Option<u8>,
    column: Column,
) -> Result<String, RenderError> {
    let mut out = Vec::new();
    write_value(value, base, decimals, column, &mut out)?;

    String::from_utf8(out).map_err(|_| RenderError::UnsafeText)
}

fn write_value(
    value: &Value<'_>,
    base: BaseType,
    decimals: Option<u8>,
    column: Column,
    out: &mut Vec<u8>,
) -> Result<(), RenderError> {
    match value {
        Value::Absent if column == Column::Message => out.extend_from_slice(b"none"),
        Value::Absent => {}
        Value::Unsigned(integer) => push_amount(out, *integer, decimals),
        Value::Signed(integer) => {
            if *integer < 0 {
                out.push(b'-');
            }

            push_amount(out, integer.unsigned_abs(), decimals);
        }
        Value::Bool(value) => out.extend_from_slice(if *value { b"true" } else { b"false" }),
        Value::Address(address) if base == BaseType::Mint && *address == NATIVE_MINT => out.extend_from_slice(b"SOL"),
        Value::Address(address) if column == Column::Display && base == BaseType::Address => {
            out.extend_from_slice(shortened(&base58(address)).as_bytes())
        }
        Value::Address(address) => out.extend_from_slice(intents_base58::encode_32(&address.0).as_bytes()),
        Value::Text(text) if column == Column::Message && !signable_value(text.as_bytes()) => {
            return Err(RenderError::UnsafeText);
        }
        Value::Text(text) if column == Column::Message => out.extend_from_slice(printed_text(text).as_bytes()),
        Value::Text(text) => out.extend_from_slice(text.as_bytes()),
        Value::Bytes([]) if column == Column::Message => out.extend_from_slice(printed_text("").as_bytes()),
        Value::Bytes(bytes) => push_hex(bytes, out),
        Value::List(items) => {
            write_list(items, column, out, |item, out| write_value(item, base, decimals, column, out))?
        }
    }

    Ok(())
}

/// One item as itself, and several joined with commas. An empty list reads as `none` in a message.
fn write_list(
    items: &[Value<'_>],
    column: Column,
    out: &mut Vec<u8>,
    mut write: impl FnMut(&Value<'_>, &mut Vec<u8>) -> Result<(), RenderError>,
) -> Result<(), RenderError> {
    if items.is_empty() && column == Column::Message {
        out.extend_from_slice(b"none");
    }

    items.iter().enumerate().try_for_each(|(at, item)| {
        if at > 0 {
            out.extend_from_slice(b", ");
        }

        write(item, out)
    })
}

/// `integer` with the decimal point `decimals` places from the right, as [`with_decimals`] prints it.
pub(crate) fn push_amount(out: &mut Vec<u8>, integer: u128, decimals: Option<u8>) {
    let mut digits = [b'0'; U128_DIGITS];
    let len = decimal_ascii(integer, &mut digits);
    let digits = digits.get(U128_DIGITS.saturating_sub(len)..).unwrap_or_default();
    let mut buffer = [0u8; AMOUNT_TEXT];
    let printed = match decimals.map(usize::from).filter(|decimals| *decimals > 0) {
        Some(decimals) => {
            crate::printed::write_decimal(digits, decimals, &mut buffer).and_then(|len| buffer.get(..len))
        }
        None => Some(digits),
    };

    out.extend_from_slice(printed.unwrap_or_default());
}

/// `count` in decimal at the end of `out`.
pub(crate) fn push_count(out: &mut Vec<u8>, count: usize) {
    push_amount(out, u128::try_from(count).unwrap_or(u128::MAX), None);
}

/// Writes the decimal digits of `integer` at the end of `digits`, and returns how many it wrote. A
/// `u64` takes its digits from `u64` division, because a digit of `u128` division costs about 110 CU
/// on SBF.
fn decimal_ascii(integer: u128, digits: &mut [u8; U128_DIGITS]) -> usize {
    let Ok(small) = u64::try_from(integer) else {
        let text = alloc::string::ToString::to_string(&integer);
        let start = U128_DIGITS.saturating_sub(text.len());
        digits.get_mut(start..).unwrap_or_default().copy_from_slice(text.as_bytes());

        return text.len();
    };

    let low_first = core::iter::successors(Some(small), |rest| (*rest >= 10).then(|| rest.div_euclid(10)));
    let ascii = |rest: u64| u8::try_from(rest.rem_euclid(10)).map_or(b'0', |digit| b'0'.saturating_add(digit));

    digits.iter_mut().rev().zip(low_first).map(|(digit, rest)| *digit = ascii(rest)).count()
}

/// The address in base58, as Solana writes it. The text is ASCII, so the lossy form replaces no
/// byte. `from_utf8` comes first because the lossy form costs about 370 CU more.
#[inline]
pub fn base58(address: &Address) -> String {
    let text = intents_base58::encode_32(&address.0).as_bytes().to_vec();

    String::from_utf8(text).unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

#[cfg(test)]
const ALPHABET: [char; 58] = [
    '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'J', 'K', 'L', 'M', 'N', 'P',
    'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'm', 'n',
    'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z',
];

#[cfg(test)]
#[allow(clippy::integer_division, reason = "the reference encoder preserves the previous digit arithmetic")]
fn base58_reference(address: &Address) -> String {
    let mut digits: Vec<u32> = Vec::with_capacity(44);

    for byte in address.0 {
        let mut carry = u32::from(byte);

        for digit in digits.iter_mut() {
            let value = (*digit << 8) | carry;
            *digit = value % 58;
            carry = value.div_euclid(58);
        }

        while carry > 0 {
            digits.push(carry % 58);
            carry = carry.div_euclid(58);
        }
    }

    let zeros = address.0.iter().take_while(|byte| **byte == 0).count();
    let leading = core::iter::repeat_n('1', zeros);
    let rest = digits.iter().rev().filter_map(|digit| ALPHABET.get(usize::try_from(*digit).ok()?));

    leading.chain(rest.copied()).collect()
}

/// The first and the last 4 characters.
fn shortened(text: &str) -> String {
    let head: String = text.chars().take(4).collect();
    let tail: String = text.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();

    format!("{head}…{tail}")
}

/// Bytes as the text prints them: two lowercase hex digits for each byte.
pub fn hex_text(bytes: &[u8]) -> String {
    let mut out = Vec::new();
    push_hex(bytes, &mut out);

    String::from_utf8(out).unwrap_or_default()
}

/// [`hex_text`] at the end of `out`.
fn push_hex(bytes: &[u8], out: &mut Vec<u8>) {
    let digit = |nibble: u8| HEX_DIGITS.get(usize::from(nibble)).copied().unwrap_or(b'0');

    out.reserve(bytes.len().saturating_mul(2));
    out.extend(bytes.iter().flat_map(|byte| [byte.div_euclid(16), byte.rem_euclid(16)].map(digit)));
}

/// The bytes that [`hex_text`] printed as `text`, or `None` for a text that it never prints.
pub fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    let nibble = |byte: u8| match byte {
        b'0'..=b'9' => byte.checked_sub(b'0'),
        b'a'..=b'f' => byte.checked_sub(b'a').and_then(|value| value.checked_add(10)),
        _ => None,
    };

    text.as_bytes()
        .chunks(2)
        .map(|pair| match pair {
            [high, low] => nibble(*high)?.checked_mul(16)?.checked_add(nibble(*low)?),
            _ => None,
        })
        .collect()
}

/// The digits in base units that [`with_decimals`] printed as `token`, or `None` for a token that it
/// never prints. So `1.5` with 6 decimals is `1500000`.
pub fn decimal_digits(token: &str, decimals: Option<u8>) -> Option<String> {
    let decimals = usize::from(decimals.unwrap_or(0));
    let mut out = alloc::vec![0; token.len().saturating_add(decimals).saturating_add(1)];
    let len = crate::printed::read_decimal(token.as_bytes(), decimals, &mut out)?;
    out.truncate(len);

    String::from_utf8(out).ok()
}

/// `100000000` with 6 decimals is `100`, and `1500000` is `1.5`.
pub fn with_decimals(digits: String, decimals: Option<u8>) -> String {
    let Some(decimals) = decimals.map(usize::from).filter(|decimals| *decimals > 0) else {
        return digits;
    };

    let mut out = alloc::vec![0; digits.len().saturating_add(decimals).saturating_add(2)];
    let len = crate::printed::write_decimal(digits.as_bytes(), decimals, &mut out).unwrap_or(0);
    out.truncate(len);

    String::from_utf8(out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn an_amount_drops_trailing_zeros() {
        assert_eq!(with_decimals("100000000".into(), Some(6)), "100");
        assert_eq!(with_decimals("1500000".into(), Some(6)), "1.5");
        assert_eq!(with_decimals("5".into(), Some(9)), "0.000000005");
        assert_eq!(with_decimals("42".into(), None), "42");
    }

    proptest! {
        #[test]
        fn hex_prints_two_lowercase_digits_for_each_byte(bytes in prop::collection::vec(any::<u8>(), 0..80)) {
            let expected: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();

            prop_assert_eq!(hex_text(&bytes), expected.clone());
            prop_assert_eq!(hex_bytes(&expected), Some(bytes));
        }
    }

    #[test]
    fn base58_matches_solana() {
        assert_eq!(base58(&Address([0; 32])), "11111111111111111111111111111111");
        let mut token = [0u8; 32];
        token.copy_from_slice(&[
            6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237, 95, 91, 55,
            145, 58, 140, 245, 133, 126, 255, 0, 169,
        ]);
        assert_eq!(base58(&Address(token)), "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
    }

    #[test]
    fn base58_matches_the_previous_encoder_on_edges() {
        for byte in [1, 0x80, 0xff] {
            for zeros in 0..=32 {
                let mut bytes = [byte; 32];
                bytes[..zeros].fill(0);
                let address = Address(bytes);
                assert_eq!(base58(&address), base58_reference(&address));
            }
        }
    }

    proptest! {
        #[test]
        fn an_amount_value_prints_as_with_decimals(integer in any::<u128>(), small in any::<u64>(), decimals in any::<u8>()) {
            for integer in [integer, u128::from(small)] {
                let expected = with_decimals(alloc::string::ToString::to_string(&integer), Some(decimals));
                let printed = render_value(&Value::Unsigned(integer), BaseType::U128, Some(decimals), Column::Message);

                prop_assert_eq!(printed, Ok(expected));
            }
        }

        #[test]
        fn base58_matches_the_previous_encoder_on_random_addresses(bytes in any::<[u8; 32]>(), zeros in 0..=32usize) {
            let mut address = Address(bytes);
            prop_assert_eq!(base58(&address), base58_reference(&address));
            address.0[..zeros].fill(0);
            prop_assert_eq!(base58(&address), base58_reference(&address));
        }
    }

    #[test]
    fn raw_address_and_mint_spellings_are_outside_the_label_namespace() {
        use intents_spec::registry::labels::{check_label_for_address, LabelError, MAX_LABEL_LEN};

        let shortest_address = base58(&Address([0; 32]));
        assert!(shortest_address.len() > MAX_LABEL_LEN);
        assert_eq!(check_label_for_address(&Address([1; 32]), &shortest_address, None), Err(LabelError::LabelLength));
        assert_eq!(check_label_for_address(&Address([1; 32]), "SOL", None), Err(LabelError::ReservedLabel));
        assert_eq!(check_label_for_address(&NATIVE_MINT, "SOL", None), Ok(()));
    }

    #[test]
    fn the_display_shortens_an_address_and_names_sol() {
        let address = Address([1; 32]);
        let rendered = render_value(&Value::Address(address), BaseType::Address, None, Column::Display).unwrap();

        assert_eq!(rendered.chars().count(), 9);
        assert_eq!(
            render_value(&Value::Address(Address::default()), BaseType::Mint, None, Column::Display).unwrap(),
            "SOL"
        );
        assert_eq!(
            render_value(&Value::Address(address), BaseType::Address, None, Column::Message).unwrap(),
            base58(&address)
        );
    }

    #[test]
    fn text_list_separators_preserve_item_boundaries() {
        let list = |first, second| Value::List(alloc::vec![Value::Text(first), Value::Text(second)]);
        let left = render_value(&list("A, B", "C"), BaseType::String, None, Column::Message).unwrap();
        let right = render_value(&list("A", "B, C"), BaseType::String, None, Column::Message).unwrap();

        assert_eq!(left, r#""A, B", C"#);
        assert_eq!(right, r#"A, "B, C""#);
    }

    #[test]
    fn a_text_that_is_not_a_plain_token_prints_in_quotes() {
        let message = |text| render_value(&Value::Text(text), BaseType::String, None, Column::Message).unwrap();

        assert_eq!(message("BONK"), "BONK");
        assert_eq!(message("Bonk Inu"), r#""Bonk Inu""#);
        assert_eq!(message(r#"a "b" \ c"#), r#""a \"b\" \\ c""#);
        assert_eq!(message("none"), r#""none""#);
        assert_eq!(message(""), r#""""#);
    }

    #[test]
    fn empty_bytes_have_a_token_in_the_current_message() {
        let empty = Value::Bytes(&[]);
        let list = Value::List(alloc::vec![empty.clone(), Value::Bytes(&[0x01])]);

        assert_eq!(render_value(&empty, BaseType::Bytes, None, Column::Message).unwrap(), r#""""#);
        assert_eq!(render_value(&list, BaseType::Bytes, None, Column::Message).unwrap(), r#""", 01"#);
    }

    #[test]
    fn the_message_refuses_text_that_can_look_like_other_text() {
        assert_eq!(
            render_value(&Value::Text("pay Аlice"), BaseType::String, None, Column::Message),
            Err(RenderError::UnsafeText)
        );
        assert_eq!(
            render_value(&Value::Text("pay Аlice"), BaseType::String, None, Column::Display).unwrap(),
            "pay Аlice"
        );
        assert_eq!(render_value(&Value::Absent, BaseType::String, None, Column::Message).unwrap(), "none");
    }
}
