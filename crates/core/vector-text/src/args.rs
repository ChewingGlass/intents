//! The data of `Verify` after Vector's tag. Vector fixes the shape of `Verify`: the tag 0 starts it
//! and the owner's signature ends it. So a fixed head and the slices after it describe the data, not
//! a borsh struct.

use bytemuck::{CheckedBitPattern, NoUninit};
use intents_spec::wire::{PodU16, Zero2, Zero4};
use solana_program_error::ProgramError;

/// The head of `Verify`'s data. The envelope, the direct arguments and the signature follow, in
/// that order. The signature runs to the end, or a buffer holds it. `Verify` holds no text: the
/// registry check renders it and returns it.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum VerifyRequestV3 {
    /// A `Passthrough` of one registry `execute`, which `check_render` renders.
    Execute { envelope_len: PodU16, zero: Zero4 } = 1,
    /// A `Passthrough` of a direct op, which `check_direct` compares and renders.
    Direct { envelope_len: PodU16, direct_len: PodU16, zero: Zero2 } = 2,
    /// Moves the nonce and runs nothing. No `Passthrough` follows.
    Cancel { envelope_len: PodU16, zero: Zero4 } = 3,
    /// Moves the nonce and pays the relay fee through an `execute` with no steps.
    RelayedCancel { envelope_len: PodU16, zero: Zero4 } = 4,
}

const _: () = assert!(core::mem::size_of::<VerifyRequestV3>() == 7);

const HEAD_LEN: usize = size_of::<VerifyRequestV3>();

/// The `u16` envelope length in the whole data of `Verify`, after Vector's tag, and where the
/// envelope starts. A client writes the envelope there after the owner signs.
#[cfg(not(target_os = "solana"))]
pub const ENVELOPE_LENGTH: core::ops::Range<usize> = 2..4;
#[cfg(not(target_os = "solana"))]
pub const ENVELOPE_START: usize = 8;

impl VerifyRequestV3 {
    fn envelope_len(self) -> usize {
        let (Self::Execute { envelope_len, .. }
        | Self::Direct { envelope_len, .. }
        | Self::Cancel { envelope_len, .. }
        | Self::RelayedCancel { envelope_len, .. }) = self;

        usize::from(envelope_len.get())
    }

    fn direct_len(self) -> usize {
        match self {
            Self::Direct { direct_len, .. } => usize::from(direct_len.get()),
            Self::Execute { .. } | Self::Cancel { .. } | Self::RelayedCancel { .. } => 0,
        }
    }
}

/// The data of `Verify` before the signature is split from the slices.
pub struct VerifyData<'a> {
    head: VerifyRequestV3,
    envelope: &'a [u8],
    after_envelope: &'a [u8],
}

pub struct VerifyArgs<'a> {
    /// The wire of the message that the owner signs around the text, unread. An empty envelope is
    /// the text alone.
    pub envelope: &'a [u8],
    pub request: Request<'a>,
    pub signature: &'a [u8],
}

pub enum Request<'a> {
    Intent(IntentCheck<'a>),
    /// A relayed cancel signs the registry's relay line. An unpaid cancel signs no registry text.
    Cancel {
        relayed: bool,
    },
}

/// The registry check that renders the registry part of the signed text.
pub enum IntentCheck<'a> {
    /// `check_render` of one `execute`.
    Render,
    /// `check_direct`, with the borsh `DirectArgs` that the verifier passes on unread.
    Direct(&'a [u8]),
}

impl<'a> VerifyData<'a> {
    pub fn read(data: &'a [u8]) -> Result<Self, ProgramError> {
        let bad = ProgramError::InvalidInstructionData;
        let (head, rest) = data.split_first_chunk::<HEAD_LEN>().ok_or(bad.clone())?;
        let head = *bytemuck::checked::try_from_bytes::<VerifyRequestV3>(head).map_err(|_| bad.clone())?;
        let (envelope, after_envelope) = rest.split_at_checked(head.envelope_len()).ok_or(bad)?;

        Ok(Self { head, envelope, after_envelope })
    }

    /// The arguments, with the signature of `signature_len` bytes at the end of the data. The direct
    /// arguments fill the bytes between the envelope and the signature exactly.
    pub fn args(self, signature_len: usize) -> Result<VerifyArgs<'a>, ProgramError> {
        let bad = ProgramError::InvalidInstructionData;
        let body_len = self.after_envelope.len().checked_sub(signature_len).ok_or(bad.clone())?;
        let (direct, signature) = self.after_envelope.split_at_checked(body_len).ok_or(bad.clone())?;
        if direct.len() != self.head.direct_len() {
            return Err(bad);
        }

        let request = match self.head {
            VerifyRequestV3::Execute { .. } => Request::Intent(IntentCheck::Render),
            VerifyRequestV3::Direct { .. } => Request::Intent(IntentCheck::Direct(direct)),
            VerifyRequestV3::Cancel { .. } => Request::Cancel { relayed: false },
            VerifyRequestV3::RelayedCancel { .. } => Request::Cancel { relayed: true },
        };

        Ok(VerifyArgs { envelope: self.envelope, request, signature })
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    const SIGNATURE: [u8; 4] = [9; 4];

    fn data(head: VerifyRequestV3, slices: &[&[u8]]) -> Vec<u8> {
        [&[bytemuck::bytes_of(&head)], slices, &[&SIGNATURE[..]]].concat().concat()
    }

    fn args(data: &[u8]) -> Result<VerifyArgs<'_>, ProgramError> {
        VerifyData::read(data)?.args(SIGNATURE.len())
    }

    fn decode(head: &[u8]) -> Result<VerifyRequestV3, bytemuck::checked::CheckedCastError> {
        bytemuck::checked::try_from_bytes(head).copied()
    }

    /// `check-call`, `signature.rs` and `vector-submit-review.ts` read these offsets.
    #[test]
    fn the_request_head_follows_the_vector_tag_and_the_envelope_follows_the_head() {
        let data = [0, 1, 3, 0, 0, 0, 0, 0, 7, 7, 7, 5, 5];
        let head = VerifyRequestV3::Execute { envelope_len: PodU16::new(3), zero: Zero4::default() };

        assert_eq!(data.first(), Some(&0));
        assert_eq!(data.get(1..8).map(decode), Some(Ok(head)));
        assert_eq!(data.get(ENVELOPE_LENGTH), Some(&[3, 0][..]));
        assert_eq!(data.get(ENVELOPE_START..11), Some(&[7; 3][..]));
        assert_eq!(ENVELOPE_START, HEAD_LEN + 1);
    }

    #[test]
    fn each_request_variant_keeps_its_bytes() {
        let len = PodU16::new;
        let requests = [
            VerifyRequestV3::Execute { envelope_len: len(0x0102), zero: Zero4::default() },
            VerifyRequestV3::Direct { envelope_len: len(0x0102), direct_len: len(0x0506), zero: Zero2::default() },
            VerifyRequestV3::Cancel { envelope_len: len(0x0102), zero: Zero4::default() },
            VerifyRequestV3::RelayedCancel { envelope_len: len(0x0102), zero: Zero4::default() },
        ];
        let bytes = [[1, 2, 1, 0, 0, 0, 0], [2, 2, 1, 6, 5, 0, 0], [3, 2, 1, 0, 0, 0, 0], [4, 2, 1, 0, 0, 0, 0]];

        for (request, bytes) in requests.iter().zip(bytes) {
            assert_eq!(bytemuck::bytes_of(request), bytes);
            assert_eq!(decode(&bytes), Ok(*request));
        }
    }

    #[test]
    fn an_unknown_tag_or_a_padding_byte_does_not_decode() {
        for head in [[0, 2, 1, 0, 0, 0, 0], [5, 2, 1, 0, 0, 0, 0], [1, 2, 1, 4, 3, 0, 0], [2, 2, 1, 6, 5, 0, 1]] {
            assert!(decode(&head).is_err());
        }
    }

    #[test]
    fn each_request_reads_its_envelope_direct_arguments_and_signature() -> Result<(), ProgramError> {
        let len = PodU16::new;
        let direct = data(
            VerifyRequestV3::Direct { envelope_len: len(1), direct_len: len(3), zero: Zero2::default() },
            &[&[7], &[1, 2, 3]],
        );
        let VerifyArgs { envelope, request: Request::Intent(check), signature } = args(&direct)? else {
            panic!("a direct request is an intent");
        };

        assert_eq!((envelope, signature), (&[7][..], &SIGNATURE[..]));
        assert!(matches!(check, IntentCheck::Direct([1, 2, 3])));

        let relayed = data(VerifyRequestV3::RelayedCancel { envelope_len: len(0), zero: Zero4::default() }, &[]);
        assert!(matches!(args(&relayed)?.request, Request::Cancel { relayed: true }));

        let cancel = data(VerifyRequestV3::Cancel { envelope_len: len(1), zero: Zero4::default() }, &[&[7]]);
        assert!(matches!(args(&cancel)?.request, Request::Cancel { relayed: false }));

        Ok(())
    }

    #[test]
    fn a_body_longer_or_shorter_than_its_stated_slices_fails() {
        let execute = VerifyRequestV3::Execute { envelope_len: PodU16::new(0), zero: Zero4::default() };
        let direct = VerifyRequestV3::Direct {
            envelope_len: PodU16::new(0),
            direct_len: PodU16::new(2),
            zero: Zero2::default(),
        };

        assert!(args(&data(execute, &[])).is_ok());
        assert!(args(&data(direct, &[b"ab"])).is_ok());
        for request in [data(execute, &[b"a"]), data(direct, &[b"a"]), data(direct, &[b"abc"])] {
            assert_eq!(args(&request).err(), Some(ProgramError::InvalidInstructionData));
        }
    }
}
