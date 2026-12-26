use super::IntentDoc;
use crate::wire::document::{CheckedPart, DocumentView};
use crate::wire::{DocumentIdV1, IntentInputs};
use crate::{Index, SpecError};

/// An intent document that `parse` validated, borrowed from its bytes. `parse` checks only the
/// layout. The input values are checked against the interface by the code that binds the two.
pub type Intent<'a> = DocumentView<'a, IntentDoc>;

impl CheckedPart for IntentDoc {
    #[inline]
    fn validate(intent: &Intent<'_>) -> Result<(), SpecError> {
        intent.check_layout()?;

        if !intent.fixed().flags.is_zero() {
            return Err(SpecError::BadCode);
        }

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

    /// The borsh bytes of input `index`.
    #[inline]
    pub fn input(&self, index: Index<IntentInputs>) -> Result<&'a [u8], SpecError> {
        let range = self.intent_inputs()?.get(usize::from(index)).ok_or(SpecError::BadIndex)?;

        self.text(*range)
    }

    /// Where input `index` sits in the intent's bytes, for a caller that replaces it in place.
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
    }

    #[test]
    fn refuses_an_input_outside_the_pool() {
        let mut fixture = IntentFixture::token_transfer();
        let last = fixture.intent_inputs.last_mut().unwrap();
        *last = crate::Text::new(last.offset(), 50);

        assert_eq!(Intent::parse(&fixture.build()).err(), Some(SpecError::OutOfBounds));
    }

    #[test]
    fn refuses_a_flag() {
        let mut fixture = IntentFixture::token_transfer();
        fixture.flags = 4;

        assert_eq!(Intent::parse(&fixture.build()).err(), Some(SpecError::BadCode));
    }

    #[test]
    fn a_read_refuses_a_held_table_outside_the_document() {
        let mut bytes = IntentFixture::token_transfer().build();
        let end = u16::try_from(bytes.len()).unwrap();
        let fixed: &mut IntentDoc = bytemuck::from_bytes_mut(&mut bytes[..core::mem::size_of::<IntentDoc>()]);
        fixed.intent_inputs = crate::Table::new(end, 1);

        assert_eq!(Intent::read(&bytes).err(), Some(SpecError::OutOfBounds));
    }
}
