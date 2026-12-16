//! The grammar of a compiled template, such as `Send {i3} {i2} to {i1}[; memo {i4}]` (`DESIGN.md`,
//! 4.5). The compiler writes each placeholder with [`Placeholder`]'s `Display`, and every reader walks
//! a template with [`Template::parts`], so the grammar has one owner.
//!
//! `[` and `]` enclose an optional segment, which a renderer leaves out when every value that it
//! names is absent. A segment holds at least one placeholder and no other segment. `[[` and `]]`
//! are literal brackets.
//!
//! A walk refuses literal text that [`crate::template::text::signable_literal`] refuses, and a placeholder
//! that the template's place cannot name. So a template that a document holds reaches signed text
//! only through the checks, even in a document that `parse_published` read.

pub mod text;
pub mod unambiguous;

#[cfg(not(target_os = "solana"))]
use core::fmt;

use crate::template::text::signable_literal;
use crate::wire::{Accounts, ImplementationInputs, Inputs, LandedOutputs, Outputs};
use crate::{Index, SpecError, ValueRef};

/// The placeholders that a template's place can name, beside inputs and outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemplateScope {
    accounts: bool,
    payers: bool,
    event: bool,
    landed: bool,
}

impl TemplateScope {
    /// An interface's display, and an implementation's message and name labels.
    pub const VALUES: Self = Self { accounts: false, payers: false, event: false, landed: false };
    /// A flow outcome's message, which can name the payers, its event's fields, and its landed
    /// outputs.
    pub const OUTCOME: Self = Self { payers: true, event: true, landed: true, ..Self::VALUES };
    #[cfg(not(target_os = "solana"))]
    const ANY: Self = Self { accounts: true, payers: true, event: true, landed: true };

    fn allows(self, placeholder: Placeholder<'_>) -> bool {
        match placeholder {
            Placeholder::Input(_) | Placeholder::ImplementationInput(_) | Placeholder::Output(_) => true,
            Placeholder::Payer(_) => self.payers,
            Placeholder::Account(_) => self.accounts,
            Placeholder::Landed(_) => self.landed,
            Placeholder::Event(_) => self.event,
        }
    }
}

/// The payer that a `{p0}` or `{p1}` placeholder and a `ValueRef::Payer` name.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
pub enum PayerRole {
    Fee = 0,
    Rent = 1,
}

/// A reference in a template: `{i3}` is input 3, `{x0}` the implementation's own input 0 (spec
/// 1.14), `{o0}` output 0, `{p0}` the fee payer, `{p1}` the rent payer, `{a2}` account 2, `{l1}`
/// landed output 1, and `{e.amounts.shares}` a field of a condition's event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholder<'t> {
    Input(Index<Inputs>),
    ImplementationInput(Index<ImplementationInputs>),
    Output(Index<Outputs>),
    Payer(PayerRole),
    Account(Index<Accounts>),
    Landed(Index<LandedOutputs>),
    Event(&'t str),
}

/// A piece of a template, in order. `Brace` is an escaped `{`, `}`, `[`, or `]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplatePart<'t> {
    Literal(&'t str),
    Brace(char),
    Placeholder(Placeholder<'t>),
    OptionalStart,
    OptionalEnd,
}

/// A template's bytes and the place that holds them. Its text is readable only through
/// [`Self::parts`], which checks each part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Template<'t> {
    bytes: &'t [u8],
    scope: TemplateScope,
}

impl<'t> Template<'t> {
    /// A template whose every part passes the checks of [`Self::parts`].
    #[cfg(not(target_os = "solana"))]
    pub fn parse(bytes: &'t [u8], scope: TemplateScope) -> Result<Self, SpecError> {
        let template = Self::unchecked(bytes, scope);
        template.parts().try_for_each(|part| part.map(|_| ()))?;

        Ok(template)
    }

    /// Checks the brackets and literal text of a template whose placeholders a compiler wrote, in any
    /// place. [`Self::parse`] checks the placeholders against the place.
    #[cfg(not(target_os = "solana"))]
    pub fn check_grammar(bytes: &'t [u8]) -> Result<(), SpecError> {
        Self::unchecked(bytes, TemplateScope::ANY).parts().try_for_each(|part| part.map(|_| ()))
    }

    /// A template that a view reads lazily. A walk still checks every part.
    pub(crate) fn unchecked(bytes: &'t [u8], scope: TemplateScope) -> Self {
        Self { bytes, scope }
    }

    /// The stored bytes, for a length or a hash. Signed text comes from [`Self::parts`].
    pub fn as_bytes(&self) -> &'t [u8] {
        self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn parts(&self) -> Parts<'t> {
        Parts { rest: self.bytes, scope: self.scope, segment: Segment::Outside }
    }

    /// Walks the template and checks each input, output, and account index against `counts`.
    pub(crate) fn check(&self, counts: crate::values::counts::Counts) -> Result<(), SpecError> {
        self.placeholders().try_for_each(|placeholder| match placeholder?.value() {
            Some(value) => counts.check_value(value),
            None => Ok(()),
        })
    }

    /// Each placeholder of the template, in order.
    pub fn placeholders(&self) -> impl Iterator<Item = Result<Placeholder<'t>, SpecError>> + 't {
        self.parts().filter_map(|part| match part {
            Ok(TemplatePart::Placeholder(placeholder)) => Some(Ok(placeholder)),
            Ok(
                TemplatePart::Literal(_)
                | TemplatePart::Brace(_)
                | TemplatePart::OptionalStart
                | TemplatePart::OptionalEnd,
            ) => None,
            Err(error) => Some(Err(error)),
        })
    }
}

/// The parts of a template. After an error, the walk ends.
#[derive(Clone)]
pub struct Parts<'t> {
    rest: &'t [u8],
    scope: TemplateScope,
    segment: Segment,
}

/// Where the walk is in relation to an optional segment.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Segment {
    Outside,
    Opened,
    HoldsPlaceholder,
}

impl<'t> Iterator for Parts<'t> {
    type Item = Result<TemplatePart<'t>, SpecError>;

    fn next(&mut self) -> Option<Self::Item> {
        let part = match self.rest {
            [] if self.segment == Segment::Outside => return None,
            [] => Err(SpecError::BadText),
            [b'{', b'{', after @ ..] => Ok((TemplatePart::Brace('{'), after)),
            [b'}', b'}', after @ ..] => Ok((TemplatePart::Brace('}'), after)),
            [b'[', b'[', after @ ..] => Ok((TemplatePart::Brace('['), after)),
            [b']', b']', after @ ..] => Ok((TemplatePart::Brace(']'), after)),
            [b'{', after @ ..] => self.placeholder(after),
            [b'}', ..] => Err(SpecError::BadText),
            [b'[', after @ ..] => self.open(after),
            [b']', after @ ..] => self.close(after),
            text => literal(text),
        };

        match part {
            Ok((part, rest)) => {
                self.rest = rest;
                Some(Ok(part))
            }
            Err(error) => {
                self.rest = &[];
                self.segment = Segment::Outside;
                Some(Err(error))
            }
        }
    }
}

impl<'t> Parts<'t> {
    fn placeholder(&mut self, after: &'t [u8]) -> Result<(TemplatePart<'t>, &'t [u8]), SpecError> {
        let end = after.iter().position(|byte| *byte == b'}').ok_or(SpecError::BadText)?;
        let (inside, rest) = after.split_at(end);
        let placeholder = Placeholder::parse(inside)?;

        if !self.scope.allows(placeholder) {
            return Err(SpecError::BadText);
        }

        if self.segment == Segment::Opened {
            self.segment = Segment::HoldsPlaceholder;
        }

        Ok((TemplatePart::Placeholder(placeholder), rest.get(1..).unwrap_or_default()))
    }

    fn open(&mut self, after: &'t [u8]) -> Result<(TemplatePart<'t>, &'t [u8]), SpecError> {
        match self.segment {
            Segment::Outside => {
                self.segment = Segment::Opened;
                Ok((TemplatePart::OptionalStart, after))
            }
            Segment::Opened | Segment::HoldsPlaceholder => Err(SpecError::BadText),
        }
    }

    fn close(&mut self, after: &'t [u8]) -> Result<(TemplatePart<'t>, &'t [u8]), SpecError> {
        match self.segment {
            Segment::HoldsPlaceholder => {
                self.segment = Segment::Outside;
                Ok((TemplatePart::OptionalEnd, after))
            }
            Segment::Outside | Segment::Opened => Err(SpecError::BadText),
        }
    }
}

/// The run of text before the next brace or bracket.
fn literal(text: &[u8]) -> Result<(TemplatePart<'_>, &[u8]), SpecError> {
    let end = text.iter().position(|byte| matches!(byte, b'{' | b'}' | b'[' | b']')).unwrap_or(text.len());
    let (run, rest) = text.split_at(end);

    if !signable_literal(run) {
        return Err(SpecError::BadText);
    }

    let run = core::str::from_utf8(run).map_err(|_| SpecError::BadText)?;

    Ok((TemplatePart::Literal(run), rest))
}

impl<'t> Placeholder<'t> {
    /// The text between the braces, such as `i3` or `e.amounts.shares`.
    pub fn parse(inside: &'t [u8]) -> Result<Self, SpecError> {
        if let Some(path) = inside.strip_prefix(b"e.") {
            return event_path(path).map(Self::Event);
        }

        let (letter, digits) = inside.split_first().ok_or(SpecError::BadText)?;
        let index = decimal(digits)?;

        match letter {
            b'i' => Ok(Self::Input(Index::new(index))),
            b'x' => Ok(Self::ImplementationInput(Index::new(index))),
            b'o' => Ok(Self::Output(Index::new(index))),
            b'p' => PayerRole::from_index(index).map(Self::Payer),
            b'a' => Ok(Self::Account(Index::new(index))),
            b'l' => Ok(Self::Landed(Index::new(index))),
            _ => Err(SpecError::BadText),
        }
    }

    /// The value that the placeholder names, or `None` for a landed output or an event field.
    pub fn value(&self) -> Option<ValueRef> {
        match *self {
            Self::Input(input) => Some(ValueRef::Input(input)),
            Self::ImplementationInput(input) => Some(ValueRef::ImplementationInput(input)),
            Self::Output(output) => Some(ValueRef::Output(output)),
            Self::Payer(role) => Some(ValueRef::Payer(role)),
            Self::Account(account) => Some(ValueRef::Account(account)),
            Self::Landed(_) | Self::Event(_) => None,
        }
    }
}

impl PayerRole {
    pub fn from_index(index: u8) -> Result<Self, SpecError> {
        match index {
            0 => Ok(Self::Fee),
            1 => Ok(Self::Rent),
            _ => Err(SpecError::BadIndex),
        }
    }

    pub fn index(self) -> u8 {
        match self {
            Self::Fee => 0,
            Self::Rent => 1,
        }
    }
}

/// A value that a template can name. Every other source has no text of its own, so a template
/// refuses it.
#[cfg(not(target_os = "solana"))]
impl TryFrom<ValueRef> for Placeholder<'static> {
    type Error = SpecError;

    fn try_from(value: ValueRef) -> Result<Self, Self::Error> {
        match value {
            ValueRef::Input(input) => Ok(Self::Input(input)),
            ValueRef::ImplementationInput(input) => Ok(Self::ImplementationInput(input)),
            ValueRef::Output(output) => Ok(Self::Output(output)),
            ValueRef::Payer(role) => Ok(Self::Payer(role)),
            ValueRef::Account(account) => Ok(Self::Account(account)),
            ValueRef::None(_)
            | ValueRef::Address(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::IntentInterface(_)
            | ValueRef::IntentImplementation(_)
            | ValueRef::StatedBuild(_) => Err(SpecError::BadText),
        }
    }
}

#[cfg(not(target_os = "solana"))]
impl fmt::Display for Placeholder<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(index) => write!(f, "{{i{}}}", u8::from(*index)),
            Self::ImplementationInput(index) => write!(f, "{{x{}}}", u8::from(*index)),
            Self::Output(index) => write!(f, "{{o{}}}", u8::from(*index)),
            Self::Payer(role) => write!(f, "{{p{}}}", role.index()),
            Self::Account(index) => write!(f, "{{a{}}}", u8::from(*index)),
            Self::Landed(index) => write!(f, "{{l{}}}", u8::from(*index)),
            Self::Event(path) => write!(f, "{{e.{path}}}"),
        }
    }
}

/// A `u8` in decimal with no leading zero, so each index has one spelling.
fn decimal(digits: &[u8]) -> Result<u8, SpecError> {
    let canonical = match digits {
        [b'0'] => true,
        [first, rest @ ..] => (b'1'..=b'9').contains(first) && rest.iter().all(u8::is_ascii_digit),
        [] => false,
    };

    if !canonical || digits.len() > 3 {
        return Err(SpecError::BadText);
    }

    let value = digits.iter().try_fold(0u16, |value, digit| {
        value.checked_mul(10).and_then(|value| value.checked_add(u16::from(digit.saturating_sub(b'0'))))
    });

    value.and_then(|value| u8::try_from(value).ok()).ok_or(SpecError::BadText)
}

/// A path of field names joined by `.`, such as `amounts.shares`.
fn event_path(path: &[u8]) -> Result<&str, SpecError> {
    let names_fit = path
        .split(|byte| *byte == b'.')
        .all(|name| !name.is_empty() && name.iter().all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_'));

    match names_fit {
        true => core::str::from_utf8(path).map_err(|_| SpecError::BadText),
        false => Err(SpecError::BadText),
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::string::{String, ToString};
    use std::vec::Vec;

    fn parts(bytes: &[u8], scope: TemplateScope) -> Result<Vec<TemplatePart<'_>>, SpecError> {
        Template::unchecked(bytes, scope).parts().collect()
    }

    #[test]
    fn a_template_splits_into_its_parts() {
        let parts = parts(b"Send {i3} {{to}} {o0}", TemplateScope::VALUES).unwrap();

        assert_eq!(
            parts,
            [
                TemplatePart::Literal("Send "),
                TemplatePart::Placeholder(Placeholder::Input(Index::new(3))),
                TemplatePart::Literal(" "),
                TemplatePart::Brace('{'),
                TemplatePart::Literal("to"),
                TemplatePart::Brace('}'),
                TemplatePart::Literal(" "),
                TemplatePart::Placeholder(Placeholder::Output(Index::new(0))),
            ]
        );
    }

    #[test]
    fn an_optional_segment_encloses_a_placeholder() {
        let parts = parts(b"memo[; memo {i4}] [[x]]", TemplateScope::VALUES).unwrap();

        assert_eq!(
            parts,
            [
                TemplatePart::Literal("memo"),
                TemplatePart::OptionalStart,
                TemplatePart::Literal("; memo "),
                TemplatePart::Placeholder(Placeholder::Input(Index::new(4))),
                TemplatePart::OptionalEnd,
                TemplatePart::Literal(" "),
                TemplatePart::Brace('['),
                TemplatePart::Literal("x"),
                TemplatePart::Brace(']'),
            ]
        );
    }

    #[test]
    fn a_segment_holds_a_placeholder_and_no_other_segment() {
        for bytes in [&b"a [b] c"[..], b"a [{i0}", b"a {i0}]", b"[[{i0}] [{i1}]]]", b"[{i0} [{i1}]]", b"]["] {
            assert_eq!(Template::parse(bytes, TemplateScope::VALUES), Err(SpecError::BadText), "{bytes:?}");
        }

        assert!(Template::parse(b"[a {i0} b][ {i1}]", TemplateScope::VALUES).is_ok());

        let unclosed = Template::unchecked(b"a [{i0}", TemplateScope::VALUES);
        assert_eq!(unclosed.parts().filter(Result::is_err).count(), 1);
    }

    #[test]
    fn a_place_names_only_its_placeholders() {
        assert_eq!(parts(b"to {a3}", TemplateScope::VALUES), Err(SpecError::BadText));
        assert_eq!(parts(b"by {p0}", TemplateScope::VALUES), Err(SpecError::BadText));
        assert!(parts(b"by {p1} {e.amounts.shares} {l2}", TemplateScope::OUTCOME).is_ok());
        assert_eq!(parts(b"{l2}", TemplateScope::VALUES), Err(SpecError::BadText));
    }

    #[test]
    fn a_literal_cannot_forge_a_separator_or_a_line() {
        for bytes in [&b"send || checked onchain"[..], b"a\nb", b"tab\t", "x\u{202e}".as_bytes(), b"a } b"] {
            assert_eq!(Template::parse(bytes, TemplateScope::VALUES), Err(SpecError::BadText), "{bytes:?}");
        }
    }

    #[test]
    fn an_index_has_one_spelling() {
        for inside in [&b"i01"[..], b"i256", b"i", b"x01", b"y1", b"p2", b"e.", b"e.a..b", b"e.a-b"] {
            assert!(Placeholder::parse(inside).is_err(), "{inside:?}");
        }

        assert_eq!(Placeholder::parse(b"i255"), Ok(Placeholder::Input(Index::new(255))));
        assert_eq!(Placeholder::parse(b"p1"), Ok(Placeholder::Payer(PayerRole::Rent)));
        assert_eq!(Placeholder::parse(b"x1"), Ok(Placeholder::ImplementationInput(Index::new(1))));
    }

    #[test]
    fn a_value_without_text_has_no_placeholder() {
        let interface = ValueRef::IntentInterface(Index::new(3));
        let input = ValueRef::Input(Index::new(3));

        assert_eq!(Placeholder::try_from(interface), Err(SpecError::BadText));
        assert_eq!(Placeholder::try_from(input), Ok(Placeholder::Input(Index::new(3))));
    }

    #[test]
    fn a_placeholder_parses_back_from_its_text() {
        let placeholders = [
            Placeholder::Input(Index::new(0)),
            Placeholder::Output(Index::new(255)),
            Placeholder::Payer(PayerRole::Fee),
            Placeholder::Payer(PayerRole::Rent),
            Placeholder::Account(Index::new(17)),
            Placeholder::Landed(Index::new(3)),
            Placeholder::Event("amounts.shares"),
        ];

        for placeholder in placeholders {
            let text = placeholder.to_string();
            let inside = text.strip_prefix('{').and_then(|text| text.strip_suffix('}')).unwrap();

            assert_eq!(Placeholder::parse(inside.as_bytes()), Ok(placeholder));
        }
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        fn rejoin(parts: &[TemplatePart<'_>]) -> String {
            parts
                .iter()
                .map(|part| match part {
                    TemplatePart::Literal(text) => (*text).to_string(),
                    TemplatePart::Brace(brace) => std::format!("{brace}{brace}"),
                    TemplatePart::Placeholder(placeholder) => placeholder.to_string(),
                    TemplatePart::OptionalStart => "[".to_string(),
                    TemplatePart::OptionalEnd => "]".to_string(),
                })
                .collect()
        }

        proptest! {
            #[test]
            fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
                let _ = Template::parse(&bytes, TemplateScope::OUTCOME);
            }

            #[test]
            fn a_template_that_parses_writes_back_to_its_bytes(
                text in "([a-z ]{0,6}(\\{[ioalx][1-9]?[0-9]\\}|\\{p[01]\\}|\\{e\\.[a-z]{1,3}\\}|\\{\\{|\\}\\}|\\[\\[|\\]\\]|\\[ ?\\{i[0-9]\\} ?\\])?){0,6}"
            ) {
                let parsed = parts(text.as_bytes(), TemplateScope::OUTCOME);
                prop_assume!(parsed.is_ok());

                prop_assert_eq!(rejoin(&parsed.unwrap()), text);
            }

            #[test]
            fn a_parsed_template_renders_only_signable_text(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
                if let Ok(parsed) = parts(&bytes, TemplateScope::OUTCOME) {
                    let joined = rejoin(&parsed);

                    prop_assert!(crate::template::text::signable_value(joined.as_bytes()));
                    prop_assert!(!joined.contains('|'));
                }
            }
        }
    }
}
