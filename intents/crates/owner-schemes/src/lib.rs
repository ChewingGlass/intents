//! The signature schemes of a bunker's owner (`programs/bunker`). Each scheme is one module behind
//! [`OwnerScheme`]. The rest of the stack sees an owner signature as a kind and opaque bytes
//! ([`OwnerSignature`]), and only the module of the kind reads the bytes.
//!
//! A scheme with a small key, such as Ed25519, uses the key in `BunkerV2.owner` as its identity. A
//! stored-key scheme uses a prepared key that a key account holds. Such a scheme also states the
//! size of its prepared key and a prepare step.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

pub mod ed25519;

use alloc::vec::Vec;

pub use ed25519::Ed25519;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemeError {
    /// The signature names another kind than the scheme that verifies it.
    WrongKind,
    /// The bytes are not a signature of the scheme, or they do not sign the message for the identity.
    WrongSignature,
}

pub trait OwnerScheme {
    const KIND: u8;
    const SIGNATURE_LEN: usize;
    type Identity: ?Sized;

    /// `message` is the signed message in parts. The scheme reads the parts in order as one message.
    fn verify(identity: &Self::Identity, message: &[&[u8]], signature: &[u8]) -> Result<(), SchemeError>;
}

/// The kinds of owner that a bunker can record in `BunkerV2.owner_kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerKind {
    Ed25519,
}

impl OwnerKind {
    pub const ALL: [Self; 1] = [Self::Ed25519];

    pub const fn get(self) -> u8 {
        match self {
            Self::Ed25519 => Ed25519::KIND,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownKind;

impl TryFrom<u8> for OwnerKind {
    type Error = UnknownKind;

    fn try_from(kind: u8) -> Result<Self, UnknownKind> {
        Self::ALL.into_iter().find(|known| known.get() == kind).ok_or(UnknownKind)
    }
}

/// An owner's signature as a request carries it: the kind of the owner, and bytes that only the
/// module of that kind reads. The kind comes from the request, so a verifier compares it with the
/// kind that it reads from trusted state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnerSignature<'a> {
    kind: u8,
    bytes: &'a [u8],
}

impl<'a> OwnerSignature<'a> {
    pub const fn new(kind: u8, bytes: &'a [u8]) -> Self {
        Self { kind, bytes }
    }

    pub const fn kind(&self) -> u8 {
        self.kind
    }

    /// The bytes as the instruction args carry them.
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Verifies the signature with scheme `S`. A signature of another kind fails.
    pub fn verify<S: OwnerScheme>(&self, identity: &S::Identity, message: &[&[u8]]) -> Result<(), SchemeError> {
        if self.kind != S::KIND {
            return Err(SchemeError::WrongKind);
        }

        S::verify(identity, message, self.bytes)
    }

    pub fn to_buf(&self) -> OwnerSignatureBuf {
        OwnerSignatureBuf { kind: self.kind, bytes: self.bytes.to_vec() }
    }
}

/// An [`OwnerSignature`] that owns its bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OwnerSignatureBuf {
    kind: u8,
    bytes: Vec<u8>,
}

impl OwnerSignatureBuf {
    pub fn new(kind: u8, bytes: Vec<u8>) -> Self {
        Self { kind, bytes }
    }

    pub fn as_signature(&self) -> OwnerSignature<'_> {
        OwnerSignature { kind: self.kind, bytes: &self.bytes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_reads_back_from_its_byte() {
        assert!(OwnerKind::ALL.into_iter().all(|kind| OwnerKind::try_from(kind.get()) == Ok(kind)));
        assert_eq!(OwnerKind::try_from(1), Err(UnknownKind));
    }

    #[test]
    fn a_signature_of_another_kind_fails_before_its_scheme_reads_it() {
        let signature = OwnerSignature::new(1, &[0; Ed25519::SIGNATURE_LEN]);

        assert_eq!(signature.verify::<Ed25519>(&[0; 32], &[]), Err(SchemeError::WrongKind));
    }

    #[test]
    fn an_owned_signature_keeps_its_kind_and_bytes() {
        let signature = OwnerSignature::new(Ed25519::KIND, &[7; 3]);

        assert_eq!(signature.to_buf().as_signature(), signature);
    }
}
