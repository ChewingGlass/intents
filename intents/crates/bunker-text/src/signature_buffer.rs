//! The signature buffer of a bunker's `execute`: the owner's signature, written in its own
//! transaction before the execute. An ML-DSA-44 signature is 2,420 bytes, so a large execute and
//! its signature do not fit one 4,096-byte transaction.
//!
//! The bunker owns the buffer at the PDA of [`SIGNATURE_BUFFER_SEED`], the bunker and the writer.
//! Only the writer can create, use or close its buffer, so no other account can block its write.
//! The execute that reads the buffer closes it to the writer.

use sdp_intents_owner_schemes::{OwnerKind, OwnerSignature};
use sdp_intents_spec::Address;

pub const SIGNATURE_BUFFER_SEED: &[u8] = b"signature-buffer";
pub const SIGNATURE_BUFFER_VERSION: u8 = 1;
/// The first 8 bytes of the SHA-256 of `account:SignatureBufferV1`, as Anchor names an account
/// type. No other account of the bunker starts with them.
pub const SIGNATURE_BUFFER_DISCRIMINATOR: [u8; 8] = [49, 163, 136, 188, 137, 20, 178, 246];

/// The start of a signature buffer. The signature follows it, and the account ends with the
/// signature. The parser requires the reserved bytes to be zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignatureBufferHeaderV1 {
    discriminator: [u8; 8],
    version: u8,
    kind: u8,
    reserved: [u8; 6],
    bunker: [u8; 32],
    writer: [u8; 32],
}

const _: () = {
    assert!(core::mem::size_of::<SignatureBufferHeaderV1>() == SignatureBufferHeaderV1::LEN);
    assert!(core::mem::align_of::<SignatureBufferHeaderV1>() == 1);
    assert!(core::mem::offset_of!(SignatureBufferHeaderV1, discriminator) == 0);
    assert!(core::mem::offset_of!(SignatureBufferHeaderV1, version) == 8);
    assert!(core::mem::offset_of!(SignatureBufferHeaderV1, kind) == 9);
    assert!(core::mem::offset_of!(SignatureBufferHeaderV1, reserved) == 10);
    assert!(core::mem::offset_of!(SignatureBufferHeaderV1, bunker) == 16);
    assert!(core::mem::offset_of!(SignatureBufferHeaderV1, writer) == 48);
    assert!(signature_buffer_len(OwnerKind::Ed25519) == 144);
    assert!(signature_buffer_len(OwnerKind::MlDsa44) == 2_500);
};

/// The length of a buffer that holds a signature of `kind`.
#[allow(clippy::arithmetic_side_effects, reason = "the assertions above evaluate the sum for every kind")]
pub const fn signature_buffer_len(kind: OwnerKind) -> usize {
    SignatureBufferHeaderV1::LEN + kind.signature_len()
}

impl SignatureBufferHeaderV1 {
    pub const LEN: usize = 80;

    pub fn new(kind: OwnerKind, bunker: &Address, writer: &Address) -> Self {
        Self {
            discriminator: SIGNATURE_BUFFER_DISCRIMINATOR,
            version: SIGNATURE_BUFFER_VERSION,
            kind: kind.get(),
            reserved: [0; 6],
            bunker: bunker.0,
            writer: writer.0,
        }
    }

    pub fn parse(bytes: &[u8; Self::LEN]) -> Result<Self, SignatureBufferError> {
        let (discriminator, rest) = bytes.split_first_chunk::<8>().ok_or(SignatureBufferError::Short)?;
        let ([version, kind], rest) = rest.split_first_chunk::<2>().ok_or(SignatureBufferError::Short)?;
        let (reserved, rest) = rest.split_first_chunk::<6>().ok_or(SignatureBufferError::Short)?;
        let (bunker, writer) = rest.split_first_chunk::<32>().ok_or(SignatureBufferError::Short)?;
        let writer = writer.first_chunk::<32>().ok_or(SignatureBufferError::Short)?;

        if *discriminator != SIGNATURE_BUFFER_DISCRIMINATOR
            || *version != SIGNATURE_BUFFER_VERSION
            || *reserved != [0; 6]
        {
            return Err(SignatureBufferError::WrongHeader);
        }

        Ok(Self {
            discriminator: *discriminator,
            version: *version,
            kind: *kind,
            reserved: *reserved,
            bunker: *bunker,
            writer: *writer,
        })
    }

    pub fn to_bytes(self) -> [u8; Self::LEN] {
        let parts: [&[u8]; 6] =
            [&self.discriminator, &[self.version], &[self.kind], &self.reserved, &self.bunker, &self.writer];
        let mut bytes = [0; Self::LEN];
        bytes.iter_mut().zip(parts.into_iter().flatten()).for_each(|(byte, part)| *byte = *part);

        bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureBufferError {
    /// The account is shorter than the header.
    Short,
    /// The header is not a version 1 buffer with zero reserved bytes.
    WrongHeader,
    /// The header names no owner kind that the bunker knows.
    WrongKind,
    /// The signature after the header is not the length of a signature of its kind.
    WrongLength,
}

/// A signature buffer, read in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignatureBuffer<'a> {
    pub bunker: Address,
    pub writer: Address,
    pub signature: OwnerSignature<'a>,
}

impl<'a> SignatureBuffer<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, SignatureBufferError> {
        let (header, signature) =
            data.split_first_chunk::<{ SignatureBufferHeaderV1::LEN }>().ok_or(SignatureBufferError::Short)?;
        let header = SignatureBufferHeaderV1::parse(header)?;
        let kind = OwnerKind::try_from(header.kind).map_err(|_| SignatureBufferError::WrongKind)?;

        if signature.len() != kind.signature_len() {
            return Err(SignatureBufferError::WrongLength);
        }

        Ok(Self {
            bunker: Address(header.bunker),
            writer: Address(header.writer),
            signature: OwnerSignature::new(header.kind, signature),
        })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::format;
    use std::vec::Vec;

    use proptest::prelude::*;

    use super::*;

    const BUNKER: Address = Address([7; 32]);
    const WRITER: Address = Address([8; 32]);

    fn buffer(kind: OwnerKind) -> Vec<u8> {
        let header = SignatureBufferHeaderV1::new(kind, &BUNKER, &WRITER).to_bytes();

        [&header[..], &std::vec![9; kind.signature_len()]].concat()
    }

    #[test]
    fn the_discriminator_is_the_anchor_name_of_the_account() {
        let hash = solana_sha256_hasher::hashv(&[b"account:SignatureBufferV1"]).to_bytes();

        assert_eq!(hash.first_chunk::<8>(), Some(&SIGNATURE_BUFFER_DISCRIMINATOR));
    }

    #[test]
    fn a_buffer_of_each_kind_reads_back() {
        for kind in OwnerKind::ALL {
            let data = buffer(kind);
            let read = SignatureBuffer::parse(&data).unwrap();

            assert_eq!(data.len(), signature_buffer_len(kind));
            assert_eq!((read.bunker, read.writer), (BUNKER, WRITER));
            assert_eq!(read.signature, OwnerSignature::new(kind.get(), &std::vec![9; kind.signature_len()]));
        }
    }

    #[test]
    fn a_short_or_long_signature_another_kind_or_a_reserved_byte_fails() {
        let data = buffer(OwnerKind::MlDsa44);

        assert_eq!(SignatureBuffer::parse(&data[..data.len() - 1]), Err(SignatureBufferError::WrongLength));
        assert_eq!(SignatureBuffer::parse(&[&data[..], &[0]].concat()), Err(SignatureBufferError::WrongLength));
        assert_eq!(SignatureBuffer::parse(&data[..79]), Err(SignatureBufferError::Short));

        let changed = |at: usize, byte: u8| {
            let mut changed = data.clone();
            changed[at] = byte;
            SignatureBuffer::parse(&changed).err()
        };
        assert_eq!(changed(9, 2), Some(SignatureBufferError::WrongKind));
        assert_eq!(changed(9, 0), Some(SignatureBufferError::WrongLength));
        assert_eq!(changed(15, 1), Some(SignatureBufferError::WrongHeader));
        assert_eq!(changed(8, 2), Some(SignatureBufferError::WrongHeader));
        assert_eq!(changed(0, 0), Some(SignatureBufferError::WrongHeader));
    }

    proptest! {
        #[test]
        fn any_bytes_parse_without_a_panic(data in proptest::collection::vec(any::<u8>(), 0..200)) {
            let _ = SignatureBuffer::parse(&data);
        }

        #[test]
        fn every_header_round_trips(bunker in any::<[u8; 32]>(), writer in any::<[u8; 32]>(), ml_dsa in any::<bool>()) {
            let kind = if ml_dsa { OwnerKind::MlDsa44 } else { OwnerKind::Ed25519 };
            let header = SignatureBufferHeaderV1::new(kind, &Address(bunker), &Address(writer));

            prop_assert_eq!(SignatureBufferHeaderV1::parse(&header.to_bytes()), Ok(header));
        }
    }
}
