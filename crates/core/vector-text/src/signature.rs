//! Where a `Verify` holds the owner's signature. A scheme with a long signature also takes a
//! signature buffer: a PDA of the verifier that holds the signature for a transaction that cannot.

use solana_program_error::ProgramError;

use crate::args::VerifyArgs;

pub const SIGNATURE_BUFFER_SEED: &[u8] = b"signature";

/// The `Verify` account after the nonce slot of an intent.
pub const INTENT_BUFFER_SLOT: usize = 6;
/// The `Verify` account after the nonce slot of a cancel.
pub const CANCEL_BUFFER_SLOT: usize = 4;

#[derive(Clone, Copy)]
pub enum SignatureLocation {
    /// The signature of this length ends the data of `Verify`.
    Inline(usize),
    /// The signature of this length ends the data of `Verify`, or a signature buffer holds it.
    InlineOrBuffer(usize),
}

/// Where one request holds its signature, and its length.
#[derive(Clone, Copy)]
pub enum HeldSignature {
    Inline(usize),
    Buffer(usize),
}

/// The account slot where a request may name a signature buffer of `size` bytes.
pub struct BufferSlot {
    pub index: usize,
    pub size: usize,
}

impl SignatureLocation {
    /// The slot that the caller reads to place the signature. Either place carries a signature of the
    /// same key over the same text, so the choice selects no other check.
    pub fn buffer_slot(&self, data: &[u8]) -> Result<Option<BufferSlot>, ProgramError> {
        let Self::InlineOrBuffer(size) = *self else { return Ok(None) };
        let index = match VerifyArgs::read(data, 0)?.invocation.is_empty() {
            true => CANCEL_BUFFER_SLOT,
            false => INTENT_BUFFER_SLOT,
        };

        Ok(Some(BufferSlot { index, size }))
    }

    /// The place of the signature, when the slot does or does not hold a buffer of the verifier.
    pub fn held(&self, buffered: bool) -> HeldSignature {
        match (*self, buffered) {
            (Self::InlineOrBuffer(size), true) => HeldSignature::Buffer(size),
            (Self::Inline(len) | Self::InlineOrBuffer(len), _) => HeldSignature::Inline(len),
        }
    }
}

impl HeldSignature {
    /// The length of the signature at the end of the data of `Verify`.
    pub fn inline_len(&self) -> usize {
        match *self {
            Self::Inline(len) => len,
            Self::Buffer(_) => 0,
        }
    }
}
