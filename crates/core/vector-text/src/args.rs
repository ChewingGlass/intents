//! The data of `Verify` and `BeginFlowStep` after the tag. Vector fixes the shape of `Verify`: the
//! tag 0 starts it and the owner's signature ends it. So a fixed head and the slices after it
//! describe the data, not a borsh struct.

use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};
use intents_spec::wire::{PodU16, PodU64, Zero2, Zero4};
use solana_program_error::ProgramError;

use crate::error::VectorTextError;

/// The fixed fields that start the data of `Verify`. The envelope follows, then the invocation and
/// the signature.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct VerifyHeadV1 {
    pub issued_at: PodU64,
    pub envelope_len: PodU16,
}

/// The fixed fields that start the data of `BeginFlowStep`. The invocation follows.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct StepHeadV1 {
    pub issued_at: PodU64,
    pub text_hash: TextHash,
}

const _: () = {
    assert!(size_of::<VerifyHeadV1>() == 10);
    assert!(core::mem::offset_of!(VerifyHeadV1, envelope_len) == 8);
    assert!(size_of::<StepHeadV1>() == 40);
    assert!(core::mem::offset_of!(StepHeadV1, text_hash) == 8);
};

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

/// The SHA-256 of the text of a flow step.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct TextHash([u8; 32]);

impl TextHash {
    pub fn of(text: &[u8]) -> Self {
        Self(solana_sha256_hasher::hash(text).to_bytes())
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

/// The data of `Verify` before the signature is split from the invocation.
pub struct VerifyData<'a> {
    head: &'a VerifyHeadV1,
    envelope: Envelope<'a>,
    after_envelope: &'a [u8],
}

pub struct VerifyArgs<'a> {
    pub issued_at: u64,
    pub envelope: Envelope<'a>,
    pub invocation: &'a [u8],
    pub signature: &'a [u8],
}

pub struct CancelArgs<'a> {
    pub envelope: Envelope<'a>,
    pub signature: &'a [u8],
}

pub enum Request<'a> {
    Intent(VerifyArgs<'a>),
    Cancel(CancelArgs<'a>),
}

/// A fixed head at the start of some data, and the bytes after it.
struct Headed<'a, T> {
    head: &'a T,
    rest: &'a [u8],
}

impl<'a, T: Pod> Headed<'a, T> {
    fn read(data: &'a [u8]) -> Result<Self, ProgramError> {
        let (head, rest) = data.split_at_checked(size_of::<T>()).ok_or(ProgramError::InvalidInstructionData)?;
        let head = bytemuck::try_from_bytes(head).map_err(|_| ProgramError::InvalidInstructionData)?;

        Ok(Self { head, rest })
    }
}

impl<'a> VerifyData<'a> {
    pub fn read(data: &'a [u8]) -> Result<Self, ProgramError> {
        let Headed { head, rest } = Headed::<VerifyHeadV1>::read(data)?;
        let (envelope, after_envelope) =
            rest.split_at_checked(usize::from(head.envelope_len.get())).ok_or(ProgramError::InvalidInstructionData)?;

        Ok(Self { head, envelope: Envelope(envelope), after_envelope })
    }

    /// Whether nothing follows the envelope. Only a cancel whose signature a buffer holds has this
    /// shape.
    pub fn ends_at_envelope(&self) -> bool {
        self.after_envelope.is_empty()
    }

    /// The arguments, with the signature of `signature_len` bytes at the end of the data.
    pub fn args(self, signature_len: usize) -> Result<VerifyArgs<'a>, ProgramError> {
        let invocation_len =
            self.after_envelope.len().checked_sub(signature_len).ok_or(ProgramError::InvalidInstructionData)?;
        let (invocation, signature) =
            self.after_envelope.split_at_checked(invocation_len).ok_or(ProgramError::InvalidInstructionData)?;

        Ok(VerifyArgs { issued_at: self.head.issued_at.get(), envelope: self.envelope, invocation, signature })
    }
}

impl<'a> VerifyArgs<'a> {
    /// Every intent has a nonempty compact invocation, so an empty one marks a cancel.
    pub fn request(self) -> Result<Request<'a>, ProgramError> {
        if !self.invocation.is_empty() {
            return Ok(Request::Intent(self));
        }

        if self.issued_at != 0 {
            return Err(VectorTextError::CancelArguments.into());
        }

        Ok(Request::Cancel(CancelArgs { envelope: self.envelope, signature: self.signature }))
    }
}

/// The data of `BeginFlowStep` after its tag. `Verify` reads the same data of each later step.
pub struct StepArgs<'a> {
    head: &'a StepHeadV1,
    pub invocation: &'a [u8],
}

impl<'a> StepArgs<'a> {
    pub fn read(data: &'a [u8]) -> Result<Self, ProgramError> {
        let Headed { head, rest } = Headed::<StepHeadV1>::read(data)?;

        Ok(Self { head, invocation: rest })
    }

    pub fn issued_at(&self) -> u64 {
        self.head.issued_at.get()
    }

    /// Refuses a step whose text differs from the one that the owner signed in the flow.
    pub fn check_text(&self, text: &[u8]) -> Result<(), ProgramError> {
        if TextHash::of(text) != self.head.text_hash {
            return Err(ProgramError::InvalidInstructionData);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;
    use crate::text::vector_cancel_message;
    use crate::Cluster;

    fn data(issued_at: u64, invocation: &[u8]) -> Vec<u8> {
        [&issued_at.to_le_bytes()[..], &[1, 0, 7], invocation, &[9; 4]].concat()
    }

    fn read(data: &[u8]) -> Result<Request<'_>, ProgramError> {
        VerifyData::read(data)?.args(4)?.request()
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
    fn a_step_reads_its_window_and_checks_its_text() {
        let data = [&7u64.to_le_bytes()[..], &TextHash::of(b"text").0, &[3]].concat();
        let step = StepArgs::read(&data).unwrap();

        assert_eq!((step.issued_at(), step.invocation), (7, &[3][..]));
        assert_eq!(step.check_text(b"text"), Ok(()));
        assert_eq!(step.check_text(b"other"), Err(ProgramError::InvalidInstructionData));
    }

    #[test]
    fn an_empty_invocation_is_a_cancel() {
        let data = data(0, &[]);
        let Ok(Request::Cancel(cancel)) = read(&data) else {
            panic!("expected a cancel");
        };

        assert_eq!((cancel.envelope.bytes(), cancel.signature), (&[7][..], &[9; 4][..]));
    }

    #[test]
    fn a_cancel_refuses_a_window() {
        let data = data(1, &[]);
        let request = read(&data);

        assert!(matches!(request, Err(error) if error == VectorTextError::CancelArguments.into()));
    }

    #[test]
    fn an_invocation_is_an_intent() {
        let data = data(5, &[3]);
        let request = read(&data);

        assert!(matches!(request, Ok(Request::Intent(args)) if args.issued_at == 5 && args.invocation == [3]));
    }

    /// `apps/wallet/src/devnet/cancel.test.ts` pins the same texts.
    #[test]
    fn the_cancel_text_names_the_lane_and_has_no_window() {
        let lane = intents_spec::Address([1; 32]);
        let suffix = "\nNetwork: Devnet\nNonce: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR";

        assert_eq!(
            vector_cancel_message(Cluster::Devnet, None, &[2; 32], None),
            alloc::format!("cancel every unsent text{suffix}")
        );
        assert_eq!(
            vector_cancel_message(Cluster::Devnet, Some(&lane), &[2; 32], None),
            alloc::format!("cancel every unsent text in lane 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi{suffix}")
        );
    }

    #[test]
    fn a_relayed_cancel_text_has_the_relay_line_before_the_network() {
        let recipient = intents_spec::Address([1; 32]);
        let fee = crate::RelayFee {
            mint: intents_spec::Address::default(),
            amount: core::num::NonZeroU64::MIN.saturating_add(4_999),
            recipient,
        };

        assert_eq!(
            vector_cancel_message(Cluster::Devnet, None, &[2; 32], Some(&fee)),
            "cancel every unsent text\nRelay: 0.000005 SOL to 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi\nNetwork: Devnet\nNonce: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR"
        );
    }
}
