use core::ops::Range;

use intents_spec::invocation::cursor::ByteCursor;
use intents_spec::invocation::verify_args::{skip_nested, LabelHintsView, SegmentLayoutView, SEGMENT_LAYOUT_LEN};
use intents_spec::SpecError;

use crate::InnerError;

/// What the crate reads of the check's data, once, in [`crate::InnerIntent::as_pda`].
pub(crate) struct CheckData<'a> {
    pub(crate) intent: &'a [u8],
    pub(crate) rent_cap_lamports: u64,
    pub(crate) expires_at: u64,
    chain_len: usize,
    guarded: usize,
    pub(crate) instructions: &'a [u8],
    /// The book whose labels the message prints, which [`crate::SignedTextPolicy`] judges.
    pub(crate) book: Option<[u8; 32]>,
}

impl<'a> CheckData<'a> {
    /// The intent, the outputs, the bumps, and the builder's bumps, each a `Vec<u8>`, then the
    /// layout, `chain_len`, the instructions, the nested intents, which only the registry reads,
    /// and the labels: the book, then the hints. The output policy that ends the
    /// registry's arguments is not part of it, because the calling program adds it.
    pub(crate) fn read(check: &'a [u8]) -> Result<Self, InnerError> {
        let mut reader = Reader { bytes: check, at: 8 };

        let intent = reader.vec()?;
        for _ in 0..3 {
            reader.vec()?;
        }

        let layout = reader.take(SEGMENT_LAYOUT_LEN)?.first_chunk::<SEGMENT_LAYOUT_LEN>().ok_or(InnerError::BadData)?;
        let layout = SegmentLayoutView::from_bytes(layout);
        layout.asserted().ok_or(InnerError::BadData)?;
        let [chain_len] = *reader.take(1)?.first_chunk::<1>().ok_or(InnerError::BadData)?;
        let instructions = reader.vec()?;
        let mut cursor =
            ByteCursor::new(reader.bytes.get(reader.at..).ok_or(InnerError::BadData)?, SpecError::Truncated);
        skip_nested(&mut cursor).map_err(|_| InnerError::BadData)?;
        let labels = match cursor.option_tag().map_err(|_| InnerError::BadData)? {
            true => Some(LabelHintsView::read(&mut cursor).map_err(|_| InnerError::BadData)?),
            false => None,
        };

        if !cursor.rest().is_empty() {
            return Err(InnerError::BadData);
        }

        Ok(Self {
            intent,
            rent_cap_lamports: layout.rent_cap_lamports(),
            expires_at: layout.expires_at(),
            chain_len: usize::from(chain_len),
            guarded: usize::from(layout.guarded()),
            instructions,
            book: labels.map(|labels| labels.book.0),
        })
    }

    /// Where the guarded accounts are among the indexed accounts.
    pub(crate) fn guarded_range(&self) -> Result<Range<usize>, InnerError> {
        let end = self.chain_len.checked_add(self.guarded).ok_or(InnerError::BadData)?;

        Ok(self.chain_len..end)
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], InnerError> {
        let end = self.at.checked_add(len).ok_or(InnerError::BadData)?;
        let bytes = self.bytes.get(self.at..end).ok_or(InnerError::BadData)?;
        self.at = end;

        Ok(bytes)
    }

    /// A borsh `Vec<u8>`: a `u32` length, then the bytes.
    fn vec(&mut self) -> Result<&'a [u8], InnerError> {
        let len = u32::from_le_bytes(*self.take(4)?.first_chunk::<4>().ok_or(InnerError::BadData)?);

        self.take(usize::try_from(len).map_err(|_| InnerError::BadData)?)
    }
}
