//! The data of `Verify` after Vector's tag. Vector fixes the shape of `Verify`: the tag 0 starts it
//! and the owner's signature ends it. So a fixed head and the slices after it describe the data, not
//! a borsh struct.

use bytemuck::{CheckedBitPattern, NoUninit};
use intents_spec::wire::{PodU16, Zero2, Zero4};
use solana_program_error::ProgramError;

/// The head of `Verify`'s data. The envelope, the text, the direct arguments and the signature
/// follow, in that order. The signature runs to the end, or a buffer holds it.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum VerifyRequestV2 {
    /// A `Passthrough` of one registry `execute`, which `check_render` renders.
    Execute { envelope_len: PodU16, text_len: PodU16, zero: Zero2 } = 1,
    /// A `Passthrough` of a direct op, which `check_direct` compares and renders.
    Direct { envelope_len: PodU16, text_len: PodU16, direct_len: PodU16 } = 2,
    /// Moves the nonce and runs nothing. No `Passthrough` follows.
    Cancel { envelope_len: PodU16, zero: Zero4 } = 3,
    /// Moves the nonce and pays the relay fee through an `execute` with no steps.
    RelayedCancel { envelope_len: PodU16, text_len: PodU16, zero: Zero2 } = 4,
}

const _: () = assert!(core::mem::size_of::<VerifyRequestV2>() == 7);

const HEAD_LEN: usize = size_of::<VerifyRequestV2>();

/// The lengths of the slices that follow the head, before the signature.
struct SliceLengths {
    envelope: usize,
    text: usize,
    direct: usize,
}

impl VerifyRequestV2 {
    fn lengths(self) -> SliceLengths {
        let (envelope, text, direct) = match self {
            Self::Execute { envelope_len, text_len, .. } | Self::RelayedCancel { envelope_len, text_len, .. } => {
                (envelope_len, text_len, PodU16::new(0))
            }
            Self::Direct { envelope_len, text_len, direct_len } => (envelope_len, text_len, direct_len),
            Self::Cancel { envelope_len, .. } => (envelope_len, PodU16::new(0), PodU16::new(0)),
        };

        SliceLengths {
            envelope: usize::from(envelope.get()),
            text: usize::from(text.get()),
            direct: usize::from(direct.get()),
        }
    }
}

/// The form of the message that the owner signs around the text, such as a Solana off-chain
/// message. Each signature scheme reads its own form.
#[derive(Clone, Copy)]
pub struct Envelope<'a>(&'a [u8]);

impl<'a> Envelope<'a> {
    /// The text alone, with no message around it.
    pub const NONE: Envelope<'static> = Envelope(&[]);

    pub fn bytes(self) -> &'a [u8] {
        self.0
    }
}

/// The data of `Verify` before the signature is split from the slices.
pub struct VerifyData<'a> {
    head: VerifyRequestV2,
    envelope: Envelope<'a>,
    after_envelope: &'a [u8],
}

pub struct VerifyArgs<'a> {
    pub envelope: Envelope<'a>,
    pub request: Request<'a>,
    pub signature: &'a [u8],
}

pub enum Request<'a> {
    Intent(IntentRequest<'a>),
    /// A relayed cancel holds the registry's relay line. An unpaid cancel holds no text.
    Cancel {
        relay_text: Option<&'a [u8]>,
    },
}

/// The registry part of the signed text, and the registry check that renders it.
pub struct IntentRequest<'a> {
    pub text: &'a [u8],
    pub check: IntentCheck<'a>,
}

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
        let head = *bytemuck::checked::try_from_bytes::<VerifyRequestV2>(head).map_err(|_| bad.clone())?;
        let (envelope, after_envelope) = rest.split_at_checked(head.lengths().envelope).ok_or(bad)?;

        Ok(Self { head, envelope: Envelope(envelope), after_envelope })
    }

    /// A cancel names its signature buffer in another account slot than an intent.
    pub fn is_cancel(&self) -> bool {
        matches!(self.head, VerifyRequestV2::Cancel { .. } | VerifyRequestV2::RelayedCancel { .. })
    }

    /// The arguments, with the signature of `signature_len` bytes at the end of the data. The text
    /// and the direct arguments fill the bytes between the envelope and the signature exactly.
    pub fn args(self, signature_len: usize) -> Result<VerifyArgs<'a>, ProgramError> {
        let bad = ProgramError::InvalidInstructionData;
        let lengths = self.head.lengths();
        let body_len = self.after_envelope.len().checked_sub(signature_len).ok_or(bad.clone())?;
        let (body, signature) = self.after_envelope.split_at_checked(body_len).ok_or(bad.clone())?;
        let (text, direct) = body.split_at_checked(lengths.text).ok_or(bad.clone())?;
        if direct.len() != lengths.direct {
            return Err(bad);
        }

        let request = match self.head {
            VerifyRequestV2::Execute { .. } => Request::Intent(IntentRequest { text, check: IntentCheck::Render }),
            VerifyRequestV2::Direct { .. } => {
                Request::Intent(IntentRequest { text, check: IntentCheck::Direct(direct) })
            }
            VerifyRequestV2::Cancel { .. } => Request::Cancel { relay_text: None },
            VerifyRequestV2::RelayedCancel { .. } => Request::Cancel { relay_text: Some(text) },
        };

        Ok(VerifyArgs { envelope: self.envelope, request, signature })
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    const SIGNATURE: [u8; 4] = [9; 4];

    fn data(head: VerifyRequestV2, slices: &[&[u8]]) -> Vec<u8> {
        [&[bytemuck::bytes_of(&head)], slices, &[&SIGNATURE[..]]].concat().concat()
    }

    fn args(data: &[u8]) -> Result<VerifyArgs<'_>, ProgramError> {
        VerifyData::read(data)?.args(SIGNATURE.len())
    }

    fn decode(head: &[u8]) -> Result<VerifyRequestV2, bytemuck::checked::CheckedCastError> {
        bytemuck::checked::try_from_bytes(head).copied()
    }

    /// `check-call`, `signature.rs` and `vector-submit-review.ts` read these offsets.
    #[test]
    fn the_request_head_follows_the_vector_tag_and_the_envelope_follows_the_head() {
        let data = [0, 1, 3, 0, 2, 0, 0, 0, 7, 7, 7, 5, 5];
        let head =
            VerifyRequestV2::Execute { envelope_len: PodU16::new(3), text_len: PodU16::new(2), zero: Zero2::default() };

        assert_eq!(data.first(), Some(&0));
        assert_eq!(data.get(1..8).map(decode), Some(Ok(head)));
        assert_eq!(data.get(8..11), Some(&[7; 3][..]));
    }

    #[test]
    fn each_request_variant_keeps_its_bytes() {
        let len = PodU16::new;
        let requests = [
            VerifyRequestV2::Execute { envelope_len: len(0x0102), text_len: len(0x0304), zero: Zero2::default() },
            VerifyRequestV2::Direct { envelope_len: len(0x0102), text_len: len(0x0304), direct_len: len(0x0506) },
            VerifyRequestV2::Cancel { envelope_len: len(0x0102), zero: Zero4::default() },
            VerifyRequestV2::RelayedCancel { envelope_len: len(0x0102), text_len: len(0x0304), zero: Zero2::default() },
        ];
        let bytes = [[1, 2, 1, 4, 3, 0, 0], [2, 2, 1, 4, 3, 6, 5], [3, 2, 1, 0, 0, 0, 0], [4, 2, 1, 4, 3, 0, 0]];

        for (request, bytes) in requests.iter().zip(bytes) {
            assert_eq!(bytemuck::bytes_of(request), bytes);
            assert_eq!(decode(&bytes), Ok(*request));
        }
    }

    #[test]
    fn an_unknown_tag_or_a_padding_byte_does_not_decode() {
        for head in [[0, 2, 1, 4, 3, 0, 0], [5, 2, 1, 4, 3, 0, 0], [1, 2, 1, 4, 3, 0, 1], [3, 2, 1, 1, 0, 0, 0]] {
            assert!(decode(&head).is_err());
        }
    }

    #[test]
    fn each_request_reads_its_envelope_text_direct_arguments_and_signature() -> Result<(), ProgramError> {
        let len = PodU16::new;
        let direct = data(
            VerifyRequestV2::Direct { envelope_len: len(1), text_len: len(2), direct_len: len(3) },
            &[&[7], b"ab", &[1, 2, 3]],
        );
        let VerifyArgs { envelope, request: Request::Intent(intent), signature } = args(&direct)? else {
            panic!("a direct request is an intent");
        };

        assert_eq!((envelope.bytes(), intent.text, signature), (&[7][..], &b"ab"[..], &SIGNATURE[..]));
        assert!(matches!(intent.check, IntentCheck::Direct([1, 2, 3])));

        let relayed = data(
            VerifyRequestV2::RelayedCancel { envelope_len: len(0), text_len: len(2), zero: Zero2::default() },
            &[b"ab"],
        );
        assert!(matches!(args(&relayed)?.request, Request::Cancel { relay_text: Some(b"ab") }));

        let cancel = data(VerifyRequestV2::Cancel { envelope_len: len(1), zero: Zero4::default() }, &[&[7]]);
        assert!(matches!(args(&cancel)?.request, Request::Cancel { relay_text: None }));

        Ok(())
    }

    #[test]
    fn a_body_longer_or_shorter_than_its_stated_slices_fails() {
        let head =
            VerifyRequestV2::Execute { envelope_len: PodU16::new(0), text_len: PodU16::new(2), zero: Zero2::default() };
        let cancel = VerifyRequestV2::Cancel { envelope_len: PodU16::new(0), zero: Zero4::default() };

        assert!(args(&data(head, &[b"ab"])).is_ok());
        for request in [data(head, &[b"a"]), data(head, &[b"abc"]), data(cancel, &[b"a"])] {
            assert_eq!(args(&request).err(), Some(ProgramError::InvalidInstructionData));
        }
    }
}
