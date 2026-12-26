use bytemuck::{CheckedBitPattern, NoUninit};

use super::entries::{Encoding, SegmentV1, MAX_ACCOUNT_BYTES};
use crate::wire::{Accounts, Checked, ImplementationAddresses, Index, IndexSet, PodU16, Zero2, Zero3, Zero4};
use crate::{SpecError, Text, ValueRef};

/// One part of an instruction's data or of a PDA's seeds, as a segment stores it.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum Segment {
    /// Bytes that the compiler encoded, read with `Implementation::text`.
    Literal {
        bytes: Text,
        zero: Zero3,
    } = 1,
    Reference {
        value: ValueRef,
        encoding: Encoding,
        zero: Zero4,
    } = 2,
    /// `length` bytes at `offset` in an account, which `owner` must own. `length` is at most 32.
    AccountBytes {
        account: Index<Accounts>,
        owner: Index<ImplementationAddresses>,
        offset: PodU16,
        length: u8,
        zero: Zero2,
    } = 3,
}

const _: () = assert!(core::mem::size_of::<Segment>() == 8);

impl Segment {
    pub fn literal(bytes: Text) -> Self {
        Self::Literal { bytes, zero: Zero3::default() }
    }

    pub fn reference(value: ValueRef, encoding: Encoding) -> Self {
        Self::Reference { value, encoding, zero: Zero4::default() }
    }

    pub fn account_bytes(
        account: Index<Accounts>,
        owner: Index<ImplementationAddresses>,
        offset: u16,
        length: u8,
    ) -> Self {
        Self::AccountBytes { account, owner, offset: PodU16::new(offset), length, zero: Zero2::default() }
    }
}

impl SegmentV1 {
    pub fn new(segment: Segment) -> Self {
        Self { segment: Checked::new(segment) }
    }

    #[inline]
    pub fn decode(&self) -> Result<Segment, SpecError> {
        let segment = self.segment.get()?;

        match segment {
            Segment::AccountBytes { length, .. } if length > MAX_ACCOUNT_BYTES => Err(SpecError::BadCode),
            Segment::Literal { .. } | Segment::Reference { .. } | Segment::AccountBytes { .. } => Ok(segment),
        }
    }

    /// The accounts whose bytes `segments` read.
    pub fn read_accounts(segments: &[SegmentV1]) -> Result<IndexSet<Accounts>, SpecError> {
        segments.iter().try_fold(IndexSet::EMPTY, |read, segment| match segment.decode()? {
            Segment::AccountBytes { account, .. } => read.with(account),
            Segment::Literal { .. } | Segment::Reference { .. } => Ok(read),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PayerRole;

    #[test]
    fn refuses_long_account_reads_and_stray_padding_bytes() {
        let too_long = SegmentV1::new(Segment::account_bytes(Index::new(0), Index::new(0), 44, 33));
        let stray = SegmentV1 { segment: Checked::from_bytes([1, 0, 0, 1, 0, 0, 0, 1]) };

        assert_eq!(too_long.decode(), Err(SpecError::BadCode));
        assert_eq!(stray.decode(), Err(SpecError::BadCode));
    }

    #[test]
    fn encoding_then_decoding_gives_the_same_segment() {
        let segments = [
            Segment::literal(Text::new(9, 4)),
            Segment::reference(ValueRef::Payer(PayerRole::Rent), Encoding::Address),
            Segment::account_bytes(Index::new(3), Index::new(1), 44, 1),
        ];

        segments.into_iter().for_each(|segment| assert_eq!(SegmentV1::new(segment).decode(), Ok(segment)));
    }
}
