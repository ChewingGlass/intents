//! The data of `Verify` after Vector's tag. Vector fixes the shape of `Verify`: the tag 0 starts it
//! and the owner's signature ends it. So a fixed head and the slices after it describe the data, not
//! a borsh struct.

use bytemuck::{CheckedBitPattern, NoUninit};
use intents_spec::wire::PodU16;
use solana_program_error::ProgramError;

/// The head of `Verify`'s data. The envelope, the direct arguments and the signature follow, in
/// that order. The signature runs to the end, or a buffer holds it, so the direct arguments are the
/// bytes between the envelope and the signature. `Verify` holds no text: the registry check renders
/// it and returns it.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum VerifyRequestV4 {
    /// A `Passthrough` of one registry `execute`, which `check_render` renders.
    Execute { envelope_len: PodU16 } = 1,
    /// A `Passthrough` of a direct op, which `check_direct` compares and renders.
    Direct { envelope_len: PodU16 } = 2,
    /// Moves the nonce and runs nothing. No `Passthrough` follows.
    Cancel { envelope_len: PodU16 } = 3,
    /// Moves the nonce and pays the relay fee through an `execute` with no steps.
    RelayedCancel { envelope_len: PodU16 } = 4,
}

const _: () = assert!(core::mem::size_of::<VerifyRequestV4>() == 3);

const HEAD_LEN: usize = size_of::<VerifyRequestV4>();

/// The `u16` envelope length in the whole data of `Verify`, after Vector's tag, and where the
/// envelope starts. A client writes the envelope there after the owner signs.
#[cfg(not(target_os = "solana"))]
pub const ENVELOPE_LENGTH: core::ops::Range<usize> = 2..4;
#[cfg(not(target_os = "solana"))]
pub const ENVELOPE_START: usize = 4;

impl VerifyRequestV4 {
    fn envelope_len(self) -> usize {
        let (Self::Execute { envelope_len }
        | Self::Direct { envelope_len }
        | Self::Cancel { envelope_len }
        | Self::RelayedCancel { envelope_len }) = self;

        usize::from(envelope_len.get())
    }
}

/// The data of `Verify` before the signature is split from the slices.
pub struct VerifyData<'a> {
    head: VerifyRequestV4,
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
        let head = *bytemuck::checked::try_from_bytes::<VerifyRequestV4>(head).map_err(|_| bad.clone())?;
        let (envelope, after_envelope) = rest.split_at_checked(head.envelope_len()).ok_or(bad)?;

        Ok(Self { head, envelope, after_envelope })
    }

    /// The arguments, with the signature of `signature_len` bytes at the end of the data. Only a
    /// direct request has bytes between the envelope and the signature.
    pub fn args(self, signature_len: usize) -> Result<VerifyArgs<'a>, ProgramError> {
        let bad = ProgramError::InvalidInstructionData;
        let body_len = self.after_envelope.len().checked_sub(signature_len).ok_or(bad.clone())?;
        let (direct, signature) = self.after_envelope.split_at_checked(body_len).ok_or(bad.clone())?;

        let request = match (self.head, direct) {
            (VerifyRequestV4::Direct { .. }, direct) => Request::Intent(IntentCheck::Direct(direct)),
            (VerifyRequestV4::Execute { .. }, []) => Request::Intent(IntentCheck::Render),
            (VerifyRequestV4::Cancel { .. }, []) => Request::Cancel { relayed: false },
            (VerifyRequestV4::RelayedCancel { .. }, []) => Request::Cancel { relayed: true },
            (
                VerifyRequestV4::Execute { .. }
                | VerifyRequestV4::Cancel { .. }
                | VerifyRequestV4::RelayedCancel { .. },
                _,
            ) => return Err(bad),
        };

        Ok(VerifyArgs { envelope: self.envelope, request, signature })
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    const SIGNATURE: [u8; 4] = [9; 4];

    fn data(head: VerifyRequestV4, slices: &[&[u8]]) -> Vec<u8> {
        [&[bytemuck::bytes_of(&head)], slices, &[&SIGNATURE[..]]].concat().concat()
    }

    fn args(data: &[u8]) -> Result<VerifyArgs<'_>, ProgramError> {
        VerifyData::read(data)?.args(SIGNATURE.len())
    }

    fn decode(head: &[u8]) -> Result<VerifyRequestV4, bytemuck::checked::CheckedCastError> {
        bytemuck::checked::try_from_bytes(head).copied()
    }

    /// `check-call`, `signature.rs` and `vector-submit-review.ts` read these offsets.
    #[test]
    fn the_request_head_follows_the_vector_tag_and_the_envelope_follows_the_head() {
        let data = [0, 1, 3, 0, 7, 7, 7, 5, 5];
        let head = VerifyRequestV4::Execute { envelope_len: PodU16::new(3) };

        assert_eq!(data.first(), Some(&0));
        assert_eq!(data.get(1..4).map(decode), Some(Ok(head)));
        assert_eq!(data.get(ENVELOPE_LENGTH), Some(&[3, 0][..]));
        assert_eq!(data.get(ENVELOPE_START..7), Some(&[7; 3][..]));
        assert_eq!(ENVELOPE_START, HEAD_LEN + 1);
    }

    #[test]
    fn each_request_variant_keeps_its_bytes() {
        let envelope_len = PodU16::new(0x0102);
        let requests = [
            VerifyRequestV4::Execute { envelope_len },
            VerifyRequestV4::Direct { envelope_len },
            VerifyRequestV4::Cancel { envelope_len },
            VerifyRequestV4::RelayedCancel { envelope_len },
        ];
        let bytes = [[1, 2, 1], [2, 2, 1], [3, 2, 1], [4, 2, 1]];

        for (request, bytes) in requests.iter().zip(bytes) {
            assert_eq!(bytemuck::bytes_of(request), bytes);
            assert_eq!(decode(&bytes), Ok(*request));
        }
    }

    #[test]
    fn an_unknown_tag_does_not_decode() {
        for head in [[0, 2, 1], [5, 2, 1]] {
            assert!(decode(&head).is_err());
        }
    }

    #[test]
    fn each_request_reads_its_envelope_direct_arguments_and_signature() -> Result<(), ProgramError> {
        let len = PodU16::new;
        let direct = data(VerifyRequestV4::Direct { envelope_len: len(1) }, &[&[7], &[1, 2, 3]]);
        let VerifyArgs { envelope, request: Request::Intent(check), signature } = args(&direct)? else {
            panic!("a direct request is an intent");
        };

        assert_eq!((envelope, signature), (&[7][..], &SIGNATURE[..]));
        assert!(matches!(check, IntentCheck::Direct([1, 2, 3])));

        let relayed = data(VerifyRequestV4::RelayedCancel { envelope_len: len(0) }, &[]);
        assert!(matches!(args(&relayed)?.request, Request::Cancel { relayed: true }));

        let cancel = data(VerifyRequestV4::Cancel { envelope_len: len(1) }, &[&[7]]);
        assert!(matches!(args(&cancel)?.request, Request::Cancel { relayed: false }));

        Ok(())
    }

    #[test]
    fn only_a_direct_request_has_bytes_between_the_envelope_and_the_signature() {
        let envelope_len = PodU16::new(0);
        let others = [
            VerifyRequestV4::Execute { envelope_len },
            VerifyRequestV4::Cancel { envelope_len },
            VerifyRequestV4::RelayedCancel { envelope_len },
        ];

        assert!(args(&data(VerifyRequestV4::Direct { envelope_len }, &[b"ab"])).is_ok());
        for head in others {
            assert!(args(&data(head, &[])).is_ok());
            assert_eq!(args(&data(head, &[b"a"])).err(), Some(ProgramError::InvalidInstructionData));
        }
    }
}
