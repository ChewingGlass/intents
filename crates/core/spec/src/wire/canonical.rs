//! The canonical layout of a derived document: the tables follow the fixed part in declaration
//! order with no gap, the pool follows the last table and ends the document, each text of the
//! fixed part lies in the pool, and the reserved bytes are zero. Each table then lies inside the
//! document, and one document has one encoding. `parse_published` skips this check, because
//! `publish` ran it once.

use super::refs::{Reserved, Table, Text};
use crate::wire::document::{DocumentView, FixedPart};
use crate::SpecError;

/// The end of `table`, when it starts at `end`, where the table before it ends.
#[inline(always)]
pub(crate) fn follow<T>(end: usize, table: Table<T>) -> Result<usize, SpecError> {
    if usize::from(table.offset()) != end {
        return Err(SpecError::NotCanonical);
    }

    let len = usize::from(table.count()).checked_mul(core::mem::size_of::<T>()).ok_or(SpecError::OutOfBounds)?;

    end.checked_add(len).ok_or(SpecError::OutOfBounds)
}

impl<T: FixedPart> DocumentView<'_, T> {
    /// Checks what follows the last table, which ends at `tables_end`: the pool, which fills the
    /// rest of the document, the texts of the fixed part, which lie in the pool, and the reserved
    /// bytes.
    pub(crate) fn check_canonical_end<const N: usize>(
        &self,
        tables_end: usize,
        texts: &[Text],
        reserved: &Reserved<N>,
    ) -> Result<(), SpecError> {
        let pool_len = self.len().checked_sub(tables_end);
        let text_fits = |text: &Text, pool_len: usize| {
            usize::from(text.offset()).checked_add(usize::from(text.len())).is_some_and(|end| end <= pool_len)
        };

        let canonical = reserved.is_zero()
            && self.fixed().pool_start() == tables_end
            && pool_len.is_some_and(|pool_len| texts.iter().all(|text| text_fits(text, pool_len)));

        match canonical {
            true => Ok(()),
            false => Err(SpecError::NotCanonical),
        }
    }
}
