//! Where a `Verify` holds the owner's signature. A scheme with a long signature also takes a
//! signature buffer: a PDA of the verifier that holds the signature for a transaction that cannot.
//! Either place carries a signature of the same key over the same text, so the choice selects no
//! other check.

pub const SIGNATURE_BUFFER_SEED: &[u8] = b"signature";

#[derive(Clone, Copy)]
pub enum SignatureLocation {
    /// The signature of this length ends the data of `Verify`.
    Inline(usize),
    /// The signature of this length ends the data of `Verify`, or a signature buffer holds it.
    InlineOrBuffer(usize),
}

impl SignatureLocation {
    /// The size of a signature buffer, if the scheme takes one.
    pub fn buffer_len(&self) -> Option<usize> {
        match *self {
            Self::Inline(_) => None,
            Self::InlineOrBuffer(len) => Some(len),
        }
    }

    /// The length of the signature at the end of the data of `Verify`.
    pub fn inline_len(&self, buffered: bool) -> usize {
        match *self {
            Self::InlineOrBuffer(_) if buffered => 0,
            Self::Inline(len) | Self::InlineOrBuffer(len) => len,
        }
    }
}
