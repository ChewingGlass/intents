//! The grammar of a compiled template, such as `Send {i3} {i2} to {i1}[; memo {i4}]` (`DESIGN.md`,
//! 4.5). The compiler writes each placeholder with [`Placeholder`]'s `Display`, and every reader walks
//! a template with [`Template::parts`], so the grammar has one owner.
//!
//! `[` and `]` enclose an optional segment, which a renderer leaves out when every value that it
//! names is absent. A segment holds at least one placeholder and no other segment. Literal text
//! holds no brace and no bracket.
//!
//! A walk refuses literal text that [`crate::template::text::signable_literal`] refuses, and a placeholder
//! that is not an input or an output. So a template that a document holds reaches signed text
//! only through the checks, even in a document that `parse_published` read.

pub mod text;
pub mod unambiguous;

#[cfg(not(target_os = "solana"))]
use core::fmt;

use crate::template::text::is_literal_byte;
use crate::wire::{ImplementationInputs, Inputs, Outputs};
use crate::{Index, SpecError, ValueRef};

/// A reference in a template: `{i3}` is input 3, `{x0}` the implementation's own input 0 (spec
/// 1.14), and `{o0}` output 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholder {
    Input(Index<Inputs>),
    ImplementationInput(Index<ImplementationInputs>),
    Output(Index<Outputs>),
}

/// A piece of a template, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplatePart<'t> {
    /// Printable ASCII, which [`crate::template::text::is_literal_byte`] checked byte by byte.
    Literal(&'t [u8]),
    Placeholder(Placeholder),
    OptionalStart,
    OptionalEnd,
}

/// A template's bytes. Its text is readable only through [`Self::parts`], which checks each part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Template<'t> {
    bytes: &'t [u8],
}

impl<'t> Template<'t> {
    /// A template whose every part passes the checks of [`Self::parts`].
    #[cfg(not(target_os = "solana"))]
    pub fn parse(bytes: &'t [u8]) -> Result<Self, SpecError> {
        let template = Self::unchecked(bytes);
        template.parts().try_for_each(|part| part.map(|_| ()))?;

        Ok(template)
    }

    /// A template that a view reads lazily. A walk still checks every part.
    pub(crate) fn unchecked(bytes: &'t [u8]) -> Self {
        Self { bytes }
    }

    /// The stored bytes, for a length or a hash. Signed text comes from [`Self::parts`].
    pub fn as_bytes(&self) -> &'t [u8] {
        self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn parts(&self) -> Parts<'t> {
        Parts { rest: self.bytes, segment: Segment::Outside }
    }

    /// Walks the template and checks each input and output index against `counts`.
    pub(crate) fn check(&self, counts: crate::values::counts::Counts) -> Result<(), SpecError> {
        self.placeholders().try_for_each(|placeholder| counts.check_value(placeholder?.value()))
    }

    /// Each placeholder of the template, in order.
    pub fn placeholders(&self) -> impl Iterator<Item = Result<Placeholder, SpecError>> + 't {
        self.parts().filter_map(|part| match part {
            Ok(TemplatePart::Placeholder(placeholder)) => Some(Ok(placeholder)),
            Ok(TemplatePart::Literal(_) | TemplatePart::OptionalStart | TemplatePart::OptionalEnd) => None,
            Err(error) => Some(Err(error)),
        })
    }
}

/// The parts of a template. After an error, the walk ends.
#[derive(Clone)]
pub struct Parts<'t> {
    rest: &'t [u8],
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

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let part = match self.rest {
            [] if self.segment == Segment::Outside => return None,
            [] => Err(SpecError::BadText),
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

/// The run of text before the next brace or bracket. Each of its bytes passes `is_literal_byte`.
fn literal(text: &[u8]) -> Result<(TemplatePart<'_>, &[u8]), SpecError> {
    let ends = |byte: &u8| !is_literal_byte(*byte) || matches!(byte, b'[' | b']');
    let (run, rest) = text.split_at(text.iter().position(ends).unwrap_or(text.len()));

    if !matches!(rest, [] | [b'{' | b'}' | b'[' | b']', ..]) {
        return Err(SpecError::BadText);
    }

    Ok((TemplatePart::Literal(run), rest))
}

impl Placeholder {
    /// The text between the braces, such as `i3`.
    pub fn parse(inside: &[u8]) -> Result<Self, SpecError> {
        let (letter, digits) = inside.split_first().ok_or(SpecError::BadText)?;
        let index = decimal(digits)?;

        match letter {
            b'i' => Ok(Self::Input(Index::new(index))),
            b'x' => Ok(Self::ImplementationInput(Index::new(index))),
            b'o' => Ok(Self::Output(Index::new(index))),
            _ => Err(SpecError::BadText),
        }
    }

    /// The value that the placeholder names.
    pub fn value(&self) -> ValueRef {
        match *self {
            Self::Input(input) => ValueRef::Input(input),
            Self::ImplementationInput(input) => ValueRef::ImplementationInput(input),
            Self::Output(output) => ValueRef::Output(output),
        }
    }
}

/// A value that a template can name. Every other source has no text of its own, so a template
/// refuses it.
#[cfg(not(target_os = "solana"))]
impl TryFrom<ValueRef> for Placeholder {
    type Error = SpecError;

    fn try_from(value: ValueRef) -> Result<Self, Self::Error> {
        match value {
            ValueRef::Input(input) => Ok(Self::Input(input)),
            ValueRef::ImplementationInput(input) => Ok(Self::ImplementationInput(input)),
            ValueRef::Output(output) => Ok(Self::Output(output)),
            ValueRef::None(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Address(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::NestedCall(_) => Err(SpecError::BadText),
        }
    }
}

#[cfg(not(target_os = "solana"))]
impl fmt::Display for Placeholder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(index) => write!(f, "{{i{}}}", u8::from(*index)),
            Self::ImplementationInput(index) => write!(f, "{{x{}}}", u8::from(*index)),
            Self::Output(index) => write!(f, "{{o{}}}", u8::from(*index)),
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

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::PayerRole;
    use std::string::{String, ToString};
    use std::vec::Vec;

    fn parts(bytes: &[u8]) -> Result<Vec<TemplatePart<'_>>, SpecError> {
        Template::unchecked(bytes).parts().collect()
    }

    #[test]
    fn a_template_splits_into_its_parts() {
        let parts = parts(b"Send {i3} to {o0}").unwrap();

        assert_eq!(
            parts,
            [
                TemplatePart::Literal(b"Send "),
                TemplatePart::Placeholder(Placeholder::Input(Index::new(3))),
                TemplatePart::Literal(b" to "),
                TemplatePart::Placeholder(Placeholder::Output(Index::new(0))),
            ]
        );
    }

    #[test]
    fn an_optional_segment_encloses_a_placeholder() {
        let parts = parts(b"memo[; memo {i4}] x").unwrap();

        assert_eq!(
            parts,
            [
                TemplatePart::Literal(b"memo"),
                TemplatePart::OptionalStart,
                TemplatePart::Literal(b"; memo "),
                TemplatePart::Placeholder(Placeholder::Input(Index::new(4))),
                TemplatePart::OptionalEnd,
                TemplatePart::Literal(b" x"),
            ]
        );
    }

    #[test]
    fn a_segment_holds_a_placeholder_and_no_other_segment() {
        for bytes in [&b"a [b] c"[..], b"a [{i0}", b"a {i0}]", b"[[{i0}] [{i1}]]", b"[{i0} [{i1}]]", b"]["] {
            assert_eq!(Template::parse(bytes), Err(SpecError::BadText), "{bytes:?}");
        }

        assert!(Template::parse(b"[a {i0} b][ {i1}]").is_ok());

        let unclosed = Template::unchecked(b"a [{i0}");
        assert_eq!(unclosed.parts().filter(Result::is_err).count(), 1);
    }

    #[test]
    fn a_template_names_only_inputs_and_outputs() {
        for bytes in [&b"to {a3}"[..], b"by {p0}", b"{l2}"] {
            assert_eq!(parts(bytes), Err(SpecError::BadText), "{bytes:?}");
        }
    }

    /// Only the renderer prints a brace, around the reference of a chained input.
    #[test]
    fn a_literal_cannot_forge_a_separator_a_line_or_a_brace() {
        let braces = [&b"a } b"[..], b"{{step 1 received}}", b"a {{", b"a }}", b"[[x]]", b"a ]]"];
        let separators = [&b"send || checked onchain"[..], b"a\nb", b"tab\t", "x\u{202e}".as_bytes()];

        for bytes in braces.into_iter().chain(separators) {
            assert_eq!(Template::parse(bytes), Err(SpecError::BadText), "{bytes:?}");
        }
    }

    #[test]
    fn an_index_has_one_spelling() {
        for inside in [&b"i01"[..], b"i256", b"i", b"x01", b"y1", b"p1", b"a1", b"e.", b"e.a..b", b"e.a-b"] {
            assert!(Placeholder::parse(inside).is_err(), "{inside:?}");
        }

        assert_eq!(Placeholder::parse(b"i255"), Ok(Placeholder::Input(Index::new(255))));
        assert_eq!(Placeholder::parse(b"x1"), Ok(Placeholder::ImplementationInput(Index::new(1))));
    }

    #[test]
    fn a_value_without_text_has_no_placeholder() {
        let input = ValueRef::Input(Index::new(3));

        for value in [ValueRef::NESTED_CALL, ValueRef::Payer(PayerRole::Fee), ValueRef::Account(Index::new(2))] {
            assert_eq!(Placeholder::try_from(value), Err(SpecError::BadText), "{value:?}");
        }

        assert_eq!(Placeholder::try_from(input), Ok(Placeholder::Input(Index::new(3))));
    }

    #[test]
    fn a_placeholder_parses_back_from_its_text() {
        let placeholders = [
            Placeholder::Input(Index::new(0)),
            Placeholder::Output(Index::new(255)),
            Placeholder::ImplementationInput(Index::new(17)),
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
                    TemplatePart::Literal(text) => core::str::from_utf8(text).unwrap().to_string(),
                    TemplatePart::Placeholder(placeholder) => placeholder.to_string(),
                    TemplatePart::OptionalStart => "[".to_string(),
                    TemplatePart::OptionalEnd => "]".to_string(),
                })
                .collect()
        }

        proptest! {
            #[test]
            fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
                let _ = Template::parse(&bytes);
            }

            #[test]
            fn a_template_that_parses_writes_back_to_its_bytes(
                text in "([a-z ]{0,6}(\\{[iox][1-9]?[0-9]\\}|\\[ ?\\{i[0-9]\\} ?\\])?){0,6}"
            ) {
                let parsed = parts(text.as_bytes());
                prop_assume!(parsed.is_ok());

                prop_assert_eq!(rejoin(&parsed.unwrap()), text);
            }

            #[test]
            fn a_parsed_template_renders_only_signable_text(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
                if let Ok(parsed) = parts(&bytes) {
                    let joined = rejoin(&parsed);

                    prop_assert!(crate::template::text::signable_value(joined.as_bytes()));
                    prop_assert!(!joined.contains('|'));
                }
            }
        }
    }
}
