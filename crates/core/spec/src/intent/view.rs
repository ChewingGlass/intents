use super::options::IntentOptions;
use super::IntentDoc;
use crate::wire::document::{CheckedPart, DocumentView};
use crate::wire::{DocumentIdV1, IntentInputs};
use crate::{Index, SpecError};

/// An intent document that `parse` validated, borrowed from its bytes. `parse` checks only the
/// layout. The input values are checked against the interface by the code that binds the two.
pub type Intent<'a> = DocumentView<'a, IntentDoc>;

impl CheckedPart for IntentDoc {
    fn validate(intent: &Intent<'_>) -> Result<(), SpecError> {
        intent.check_layout()?;
        IntentOptions::from_flags(intent.fixed().flags)?;

        let pool = intent.pool()?;

        intent.intent_inputs()?.iter().try_for_each(|input| pool.text(*input).map(|_| ()))
    }
}

impl<'a> Intent<'a> {
    pub fn interface(&self) -> &'a DocumentIdV1 {
        &self.fixed().interface
    }

    pub fn implementation(&self) -> &'a DocumentIdV1 {
        &self.fixed().implementation
    }

    pub fn options(&self) -> Result<IntentOptions, SpecError> {
        IntentOptions::from_flags(self.fixed().flags)
    }

    /// The borsh bytes of input `index`.
    pub fn input(&self, index: Index<IntentInputs>) -> Result<&'a [u8], SpecError> {
        let range = self.intent_inputs()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;

        self.text(*range)
    }

    /// Where input `index` sits in the intent's bytes, for a caller that blanks it in place.
    #[cfg(not(target_os = "solana"))]
    pub fn input_range(&self, index: Index<IntentInputs>) -> Result<core::ops::Range<usize>, SpecError> {
        let range = self.intent_inputs()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;
        let start = crate::wire::document::FixedPart::pool_start(self.fixed())
            .checked_add(usize::from(range.offset()))
            .ok_or(SpecError::OutOfBounds)?;
        let end = start.checked_add(usize::from(range.len())).ok_or(SpecError::OutOfBounds)?;

        Ok(start..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::IntentFixture;

    #[test]
    fn reads_each_input_in_place() {
        let bytes = IntentFixture::token_transfer().build();
        let intent = Intent::parse(&bytes).unwrap();

        assert_eq!(intent.intent_inputs().unwrap().len(), 5);
        assert_eq!(intent.input(Index::new(3)).unwrap(), 100_000_000u64.to_le_bytes());
        assert_eq!(intent.input(Index::new(4)).unwrap(), [0]);
        assert_eq!(intent.options(), Ok(IntentOptions::default()));
    }

    #[test]
    fn refuses_an_input_outside_the_pool() {
        let mut fixture = IntentFixture::token_transfer();
        let last = fixture.intent_inputs.last_mut().unwrap();
        *last = crate::Text::new(last.offset(), 50);

        assert_eq!(Intent::parse(&fixture.build()).err(), Some(SpecError::OutOfBounds));
    }

    #[test]
    fn refuses_an_unknown_option() {
        let mut fixture = IntentFixture::token_transfer();
        fixture.flags = crate::IntentFlags::from_bits(0x10);

        assert_eq!(Intent::parse(&fixture.build()).err(), Some(SpecError::BadCode));
    }

    #[test]
    fn the_view_is_two_references() {
        assert_eq!(core::mem::size_of::<Intent>(), 3 * core::mem::size_of::<usize>());
    }
}
