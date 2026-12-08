use core::ops::Range;

use sdp_intents_spec::verify_args::{SegmentLayoutView, SnapshotPlace, SEGMENT_LAYOUT_LEN};

use crate::InnerError;

/// What the crate reads of the check's data, once, in [`crate::InnerIntent::as_pda`].
pub(crate) struct CheckData<'a> {
    pub(crate) intent: &'a [u8],
    pub(crate) rent_cap_lamports: u64,
    pub(crate) expires_at: u64,
    chain_len: usize,
    guarded: usize,
    /// Where the check puts the guards, which the run evaluates after the instructions.
    pub(crate) place: SnapshotPlace,
    pub(crate) instructions: &'a [u8],
    /// The book whose labels the message prints, which [`crate::SignedTextPolicy`] judges.
    pub(crate) book: Option<[u8; 32]>,
    /// The book's hinted entries, each a little-endian `u16`.
    pub(crate) hints: &'a [u8],
}

impl<'a> CheckData<'a> {
    /// The intent, the outputs, the bumps, and the builder's bumps, each a `Vec<u8>`, then the
    /// layout, `chain_len`, the instructions, the witnesses of the intent outputs, which only the
    /// registry reads, and the labels: the book, then the hints.
    pub(crate) fn read(check: &'a [u8]) -> Result<Self, InnerError> {
        let mut reader = Reader { bytes: check, at: 8 };

        let intent = reader.vec()?;
        for _ in 0..3 {
            reader.vec()?;
        }

        let layout = reader.take(SEGMENT_LAYOUT_LEN)?.first_chunk::<SEGMENT_LAYOUT_LEN>().ok_or(InnerError::BadData)?;
        let layout = SegmentLayoutView::from_bytes(layout);
        let place = layout.snapshot_place().ok_or(InnerError::BadData)?;
        let [chain_len] = *reader.take(1)?.first_chunk::<1>().ok_or(InnerError::BadData)?;
        let instructions = reader.vec()?;
        reader.vec()?;
        let (book, hints) = match reader.take(1)? {
            [0] => (None, &[][..]),
            [1] => {
                let (book, hints) = reader.vec()?.split_first_chunk::<32>().ok_or(InnerError::BadData)?;

                (Some(*book), hints)
            }
            _ => return Err(InnerError::BadData),
        };

        if reader.at != check.len() {
            return Err(InnerError::BadData);
        }

        Ok(Self {
            intent,
            rent_cap_lamports: layout.rent_cap_lamports(),
            expires_at: layout.expires_at(),
            chain_len: usize::from(chain_len),
            guarded: usize::from(layout.guarded()),
            place,
            instructions,
            book,
            hints,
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
