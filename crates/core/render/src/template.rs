//! Renders a compiled template, such as `Send {i3} {i2} to {i1}`, in one of two columns.
//!
//! The message names an asset by its mint address or SOL, or by a label (`names.rs`).

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use intents_engine::Chain;
use intents_spec::template::text::signable_value;
use intents_spec::template::PayerRole;
use intents_spec::values::mint::NATIVE_MINT;
use intents_spec::{Address, BaseType, Placeholder, Template, TemplatePart};

use crate::values::{Typed, Value, Values};
use crate::RenderError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// The signed text. A string or a book label that is not a plain token prints in quotes.
    Message,
    /// The signed text before quotes: a string and a book label print as they are. History reads a
    /// text that states `Commitment v1:` with it.
    BareMessage,
    LegacyMessage,
    Display,
}

impl Column {
    /// Whether the column renders a signed text, so a value holds only printable ASCII.
    pub fn signed(self) -> bool {
        matches!(self, Self::Message | Self::BareMessage | Self::LegacyMessage)
    }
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
        let rendered = template.parts().try_fold(Rendered::default(), |mut rendered, part| {
            match part.map_err(|_| RenderError::BadTemplate)? {
                TemplatePart::Literal(text) => rendered.text().push_str(text),
                TemplatePart::Brace(brace) => rendered.text().push(brace),
                TemplatePart::Placeholder(placeholder) => {
                    let typed = self.typed(placeholder)?;
                    let present = !matches!(typed.value, Value::Absent);

                    match nested_block(&typed, column) {
                        Some(block) => rendered.push_block(&block),
                        None => rendered.push_value(&self.placeholder_text(&typed, column)?, present),
                    }
                }
                TemplatePart::OptionalStart => rendered.segment = Some(Segment::default()),
                TemplatePart::OptionalEnd => rendered.close_segment(),
            }

            Ok::<_, RenderError>(rendered)
        })?;

        Ok(rendered.out)
    }

    fn typed(&self, placeholder: Placeholder) -> Result<Typed<'_>, RenderError> {
        match placeholder {
            Placeholder::Input(index) => self.input(index),
            Placeholder::ImplementationInput(index) => self.implementation_input(index),
            Placeholder::Output(index) => self.output(index),
            Placeholder::Payer(PayerRole::Fee) => Ok(address(*self.recipe.payers().fee)),
            Placeholder::Payer(PayerRole::Rent) => Ok(address(*self.recipe.payers().rent)),
            Placeholder::Account(index) => Ok(address(*self.recipe.address(index).ok_or(RenderError::Unresolved)?)),
        }
    }

    fn placeholder_text(&self, typed: &Typed<'_>, column: Column) -> Result<String, RenderError> {
        match (&typed.value, typed.base) {
            (Value::List(items), BaseType::Address | BaseType::Mint) => {
                let items =
                    items.iter().map(|item| self.named_value(item, typed, column)).collect::<Result<Vec<_>, _>>()?;

                Ok(list_text(items, column))
            }
            (value, _) => self.named_value(value, typed, column),
        }
    }
}

/// A nested intent's block in a message: its text on the next line, indented. A display names it
/// inline.
fn nested_block(typed: &Typed<'_>, column: Column) -> Option<String> {
    let nested = matches!(typed.base, BaseType::Intent | BaseType::StatedIntent);
    let message = column.signed();

    match &typed.value {
        Value::Text(text) if nested && message => Some(format!("\n{}", crate::intent::indented(text))),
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

/// The text so far, the optional segment that the walk is in, and whether the next text starts a
/// new line because a nested block ends the text so far.
#[derive(Default)]
struct Rendered {
    out: String,
    segment: Option<Segment>,
    after_block: bool,
}

#[derive(Default)]
struct Segment {
    text: String,
    names_a_present_value: bool,
    took_line_break: bool,
}

impl Rendered {
    fn text(&mut self) -> &mut String {
        let line_break = core::mem::take(&mut self.after_block);
        let text = match &mut self.segment {
            Some(segment) => {
                segment.took_line_break |= line_break;
                &mut segment.text
            }
            None => &mut self.out,
        };

        if line_break {
            text.push('\n');
        }

        text
    }

    fn push_value(&mut self, text: &str, present: bool) {
        if let Some(segment) = &mut self.segment {
            segment.names_a_present_value |= present;
        }

        self.text().push_str(text);
    }

    fn push_block(&mut self, block: &str) {
        self.after_block = false;
        self.push_value(block, true);
        self.after_block = true;
    }

    /// A segment that the walk leaves out gives back the line break that it took.
    fn close_segment(&mut self) {
        match self.segment.take() {
            Some(segment) if segment.names_a_present_value => self.out.push_str(&segment.text),
            Some(segment) => self.after_block |= segment.took_line_break,
            None => {}
        }
    }
}

impl<C: Chain> Values<'_, '_, C> {
    fn named_value(&self, value: &Value<'_>, typed: &Typed<'_>, column: Column) -> Result<String, RenderError> {
        if let (Value::Address(address), BaseType::Address | BaseType::Mint) = (value, typed.base) {
            if let Some(named) = self.named(address, column) {
                return Ok(named);
            }
        }

        render_value(value, typed.base, typed.decimals, column)
    }
}

fn address<'v>(address: Address) -> Typed<'v> {
    Typed { value: Value::Address(address), base: BaseType::Address, decimals: None }
}

fn render_value(
    value: &Value<'_>,
    base: BaseType,
    decimals: Option<u8>,
    column: Column,
) -> Result<String, RenderError> {
    let rendered = match value {
        Value::Absent if column != Column::Display => "none".to_owned(),
        Value::Absent => String::new(),
        Value::Unsigned(integer) => with_decimals(integer.to_string(), decimals),
        Value::Signed(integer) if *integer < 0 => {
            format!("-{}", with_decimals(integer.unsigned_abs().to_string(), decimals))
        }
        Value::Signed(integer) => with_decimals(integer.to_string(), decimals),
        Value::Bool(value) => value.to_string(),
        Value::Address(address) if base == BaseType::Mint && *address == NATIVE_MINT => "SOL".to_owned(),
        Value::Address(address) if column == Column::Display && base == BaseType::Address => {
            shortened(&base58(address))
        }
        Value::Address(address) => base58(address),
        Value::Text(text) if column.signed() && !signable_value(text.as_bytes()) => {
            return Err(RenderError::UnsafeText);
        }
        Value::Text(text) if column == Column::Message => printed_text(text),
        Value::Text(text) => (*text).to_owned(),
        Value::Bytes([]) if column == Column::Message => printed_text(""),
        Value::Bytes(bytes) => hex_text(bytes),
        Value::List(items) => {
            let items = items
                .iter()
                .map(|item| {
                    let text = render_value(item, base, decimals, column)?;

                    match (item, column) {
                        (Value::Text(_), Column::BareMessage) => Ok(format!("{text:?}")),
                        _ => Ok(text),
                    }
                })
                .collect::<Result<Vec<_>, RenderError>>()?;
            list_text(items, column)
        }
    };

    Ok(rendered)
}

/// One item as itself, and several joined with commas. An empty list reads as `none` in a message.
fn list_text(items: Vec<String>, column: Column) -> String {
    match items.is_empty() && column.signed() {
        true => "none".to_owned(),
        false => items.join(", "),
    }
}

/// The address in base58, as Solana writes it.
#[allow(clippy::indexing_slicing, reason = "encode_32 returns the number of ASCII bytes written into its fixed buffer")]
pub fn base58(address: &Address) -> String {
    let mut encoded = [0; five8::BASE58_ENCODED_32_MAX_LEN];
    let len = usize::from(five8::encode_32(&address.0, &mut encoded));

    String::from_utf8_lossy(&encoded[..len]).into_owned()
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
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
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

/// Appends `value` in decimal with at least `width` digits, so `5` with width 2 is `05`. A width
/// above 20, the digits of `u64::MAX`, prints 20.
pub(crate) fn push_integer(text: &mut String, value: u64, width: usize) {
    let low_first = core::iter::successors(Some(value), |rest| (*rest >= 10).then(|| rest.div_euclid(10)));
    let mut digits = [b'0'; 20];
    let len = digits.iter_mut().zip(low_first).map(|(digit, rest)| *digit = ascii_digit(rest)).count();

    text.extend(digits.iter().take(len.max(width)).rev().map(|digit| char::from(*digit)));
}

fn ascii_digit(value: u64) -> u8 {
    u8::try_from(value.rem_euclid(10)).map_or(b'0', |digit| b'0'.saturating_add(digit))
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

    #[test]
    fn an_integer_pads_to_its_width() {
        let pushed = |value, width| {
            let mut text = String::from("x");
            push_integer(&mut text, value, width);
            text
        };

        assert_eq!(pushed(0, 1), "x0");
        assert_eq!(pushed(5, 2), "x05");
        assert_eq!(pushed(1234, 2), "x1234");
        assert_eq!(pushed(u64::MAX, 4), alloc::format!("x{}", u64::MAX));
    }

    proptest! {
        #[test]
        fn an_integer_prints_as_the_formatter(value in any::<u64>(), width in 0..=20usize) {
            let mut text = String::new();
            push_integer(&mut text, value, width);
            prop_assert_eq!(text, alloc::format!("{value:0width$}"));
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
        assert_eq!(render_value(&empty, BaseType::Bytes, None, Column::BareMessage).unwrap(), "");
        assert_eq!(render_value(&empty, BaseType::Bytes, None, Column::LegacyMessage).unwrap(), "");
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
