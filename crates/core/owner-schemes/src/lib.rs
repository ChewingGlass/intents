//! The signature schemes of an owner. Each scheme is one module, and only that module reads the bytes
//! of its keys and signatures. Each module also states the lengths that a Vector verifier and a
//! host read: `KEY_LEN`, `ADDED_LEN` and `SIGNATURE`. A program takes them from its scheme's module.
//! Host code that handles every scheme takes them from [`Scheme`].
//!
//! A program build has no `alloc`, so code that allocates on chain does not compile.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

#[cfg(any(test, not(target_os = "solana")))]
extern crate alloc;

pub mod ed25519;
pub mod ml_dsa_44;
pub mod offchain;
#[cfg(not(target_os = "solana"))]
mod scheme;

#[cfg(not(target_os = "solana"))]
pub use scheme::Scheme;

/// Where a Vector `Verify` holds the owner's signature. A scheme with a long signature also takes a
/// signature buffer: a PDA of the verifier that holds the signature for a transaction that cannot.
/// Either place carries a signature of the same key over the same text, so the choice selects no
/// other check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureLocation {
    /// The signature of this length ends the data of `Verify`.
    Inline(usize),
    /// The signature of this length ends the data of `Verify`, or a signature buffer holds it.
    InlineOrBuffer(usize),
}

impl SignatureLocation {
    /// The size of a signature buffer, if the scheme takes one.
    pub const fn buffer_len(self) -> Option<usize> {
        match self {
            Self::Inline(_) => None,
            Self::InlineOrBuffer(len) => Some(len),
        }
    }

    pub const fn signature_len(self) -> usize {
        match self {
            Self::Inline(len) | Self::InlineOrBuffer(len) => len,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemeError {
    /// The bytes are not a signature of the scheme, or they do not sign the message for the key.
    WrongSignature,
    /// The bytes are not a key of the scheme.
    WrongKey,
}
