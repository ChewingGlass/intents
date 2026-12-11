//! The key account of an owner whose scheme stores its key ([`StoredKeyScheme`]): a header, the
//! scheme's public key, then its prepared form. The bunker owns it at the PDA of
//! [`OWNER_KEY_SEED`], the kind and the SHA-256 of the key. `register_key` grows the account in
//! parts and prepares the key as it grows, so the account holds a key only at its full length.
//!
//! The addresses of the bunkers that the key owns follow the fixed part ([`owned_bunkers`]). An
//! Ed25519 owner's key account holds only the header and the list, at the PDA of the kind and the
//! key. Only a wallet's list of bunkers reads the list, so no check of a signature depends on it.
//!
//! A program reads the prepared form in place. Account data starts at a multiple of 8, and the
//! layout puts the prepared form at a multiple of the scheme's alignment. A host copy of the data
//! has no such alignment, so a host prepares the public key in memory.

use core::marker::PhantomData;

use sdp_intents_owner_schemes::{MlDsa44, OwnerKind, SchemeError, StoredKeyScheme};
use sdp_intents_spec::Address;

pub const OWNER_KEY_SEED: &[u8] = b"owner-key";
pub const OWNER_KEY_VERSION: u8 = 1;

/// The owner that a stored key controls as: the SHA-256 of the key, which `BunkerV1.owner` records
/// and the key account's seeds name.
#[cfg(not(target_os = "solana"))]
pub fn stored_key_owner(public_key: &[u8]) -> [u8; 32] {
    solana_sha256_hasher::hashv(&[public_key]).to_bytes()
}

/// The start of a key account. The parser requires the reserved bytes to be zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnerKeyHeaderV1 {
    version: u8,
    kind: u8,
    reserved: [u8; 6],
}

const _: () = {
    assert!(core::mem::size_of::<OwnerKeyHeaderV1>() == OwnerKeyHeaderV1::LEN);
    assert!(core::mem::align_of::<OwnerKeyHeaderV1>() == 1);
    assert!(core::mem::offset_of!(OwnerKeyHeaderV1, version) == 0);
    assert!(core::mem::offset_of!(OwnerKeyHeaderV1, kind) == 1);
    assert!(core::mem::offset_of!(OwnerKeyHeaderV1, reserved) == 2);
};

impl OwnerKeyHeaderV1 {
    pub const LEN: usize = 8;

    pub const fn new(kind: u8) -> Self {
        Self { version: OWNER_KEY_VERSION, kind, reserved: [0; 6] }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, OwnerKeyError> {
        let [version, kind, reserved @ ..] = *bytes.first_chunk::<{ Self::LEN }>().ok_or(OwnerKeyError::Partial)?;
        if version != OWNER_KEY_VERSION || reserved != [0; 6] {
            return Err(OwnerKeyError::WrongHeader);
        }

        Ok(Self::new(kind))
    }

    pub const fn kind(&self) -> u8 {
        self.kind
    }

    pub const fn to_bytes(self) -> [u8; Self::LEN] {
        let [a, b, c, d, e, f] = self.reserved;

        [self.version, self.kind, a, b, c, d, e, f]
    }
}

/// The offsets of the key account of scheme `S`.
pub struct OwnerKeyLayout<S>(PhantomData<S>);

#[allow(
    clippy::arithmetic_side_effects,
    reason = "each sum is a constant that the assertions below evaluate for every scheme"
)]
impl<S: StoredKeyScheme> OwnerKeyLayout<S> {
    pub const PUBLIC_KEY_OFFSET: usize = OwnerKeyHeaderV1::LEN;
    pub const PREPARED_OFFSET: usize = Self::PUBLIC_KEY_OFFSET + S::PUBLIC_KEY_LEN;
    pub const LEN: usize = Self::PREPARED_OFFSET + S::PREPARED_LEN;
}

const _: () = {
    assert!(OwnerKeyLayout::<MlDsa44>::PREPARED_OFFSET == 1_320);
    assert!(OwnerKeyLayout::<MlDsa44>::PREPARED_OFFSET.is_multiple_of(MlDsa44::PREPARED_ALIGN));
    assert!(OwnerKeyLayout::<MlDsa44>::LEN == 21_864);
    assert!(owner_key_fixed_len(OwnerKind::Ed25519) == 8);
    assert!(core::mem::size_of::<Address>() == OWNED_BUNKER_LEN);
    assert!(core::mem::align_of::<Address>() == 1);
};

/// One entry of the list of bunkers after the fixed part: a bunker's address.
pub const OWNED_BUNKER_LEN: usize = 32;

/// The fixed part of the key account of `kind`, before the list of bunkers. An Ed25519 key fits in
/// `BunkerV1.owner`, so its key account holds only the header.
pub const fn owner_key_fixed_len(kind: OwnerKind) -> usize {
    match kind {
        OwnerKind::Ed25519 => OwnerKeyHeaderV1::LEN,
        OwnerKind::MlDsa44 => OwnerKeyLayout::<MlDsa44>::LEN,
    }
}

/// The length of the key account of `kind` that lists `bunkers` bunkers.
#[cfg(not(target_os = "solana"))]
pub fn owner_key_len(kind: OwnerKind, bunkers: usize) -> Option<usize> {
    bunkers.checked_mul(OWNED_BUNKER_LEN)?.checked_add(owner_key_fixed_len(kind))
}

/// The bunkers that the key account of `kind` lists, in place. `accept_owner` moves a bunker from
/// the list of the old owner to the list of the new one. A reader still compares each bunker's owner.
pub fn owned_bunkers(data: &[u8], kind: OwnerKind) -> Result<&[Address], OwnerKeyError> {
    if OwnerKeyHeaderV1::parse(data)?.kind() != kind.get() {
        return Err(OwnerKeyError::WrongKind);
    }

    let list = data.get(owner_key_fixed_len(kind)..).ok_or(OwnerKeyError::Partial)?;

    bytemuck::try_cast_slice(list).map_err(|_| OwnerKeyError::BadList)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerKeyError {
    /// The account is shorter than a complete key account of the scheme.
    Partial,
    /// The header is not version 1 with zero reserved bytes.
    WrongHeader,
    /// The header names another kind than the scheme.
    WrongKind,
    /// The bytes after the fixed part are not whole bunker addresses.
    BadList,
}

/// A complete key account of scheme `S`, read in place. The list of bunkers after it is not read.
pub struct OwnerKey<'a, S> {
    public_key: &'a [u8],
    prepared: &'a [u8],
    scheme: PhantomData<S>,
}

impl<'a, S: StoredKeyScheme> OwnerKey<'a, S> {
    pub fn parse(data: &'a [u8]) -> Result<Self, OwnerKeyError> {
        if data.len() < OwnerKeyLayout::<S>::LEN {
            return Err(OwnerKeyError::Partial);
        }

        if OwnerKeyHeaderV1::parse(data)?.kind() != S::KIND {
            return Err(OwnerKeyError::WrongKind);
        }

        let fixed = data.get(..OwnerKeyLayout::<S>::LEN).ok_or(OwnerKeyError::Partial)?;
        let (head, prepared) =
            fixed.split_at_checked(OwnerKeyLayout::<S>::PREPARED_OFFSET).ok_or(OwnerKeyError::Partial)?;
        let public_key = head.get(OwnerKeyLayout::<S>::PUBLIC_KEY_OFFSET..).ok_or(OwnerKeyError::Partial)?;

        Ok(Self { public_key, prepared, scheme: PhantomData })
    }

    pub fn public_key(&self) -> &'a [u8] {
        self.public_key
    }

    /// The prepared key in place. Data that does not start at a multiple of 8 fails.
    pub fn identity(&self) -> Result<&'a S::Identity, SchemeError> {
        S::identity(self.prepared)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use alloc::vec;
    use std::format;

    use proptest::prelude::*;
    use sdp_intents_owner_schemes::OwnerScheme;

    use super::*;

    type Layout = OwnerKeyLayout<MlDsa44>;

    #[test]
    fn a_full_key_account_of_the_kind_parses() {
        let mut data = vec![0; Layout::LEN];
        data[..8].copy_from_slice(&OwnerKeyHeaderV1::new(MlDsa44::KIND).to_bytes());
        data[8..1_320].fill(7);
        let key = OwnerKey::<MlDsa44>::parse(&data).unwrap();

        assert_eq!(key.public_key(), [7; 1_312].as_slice());
    }

    /// The list of bunkers after the fixed part does not change the key, and each kind's list
    /// starts after its own fixed part.
    #[test]
    fn a_key_account_lists_its_bunkers_after_the_fixed_part() {
        let mut data = vec![0; Layout::LEN];
        data[..8].copy_from_slice(&OwnerKeyHeaderV1::new(MlDsa44::KIND).to_bytes());
        data[8..1_320].fill(7);
        assert_eq!(owned_bunkers(&data, OwnerKind::MlDsa44), Ok([].as_slice()));
        data.extend([[1; 32], [2; 32]].concat());

        assert_eq!(OwnerKey::<MlDsa44>::parse(&data).unwrap().public_key(), [7; 1_312].as_slice());
        assert_eq!(owned_bunkers(&data, OwnerKind::MlDsa44), Ok([Address([1; 32]), Address([2; 32])].as_slice()));
        assert_eq!(owner_key_len(OwnerKind::MlDsa44, 2), Some(data.len()));
        assert_eq!(owned_bunkers(&data[..data.len() - 1], OwnerKind::MlDsa44), Err(OwnerKeyError::BadList));
        assert_eq!(owned_bunkers(&data, OwnerKind::Ed25519), Err(OwnerKeyError::WrongKind));
        assert_eq!(owned_bunkers(&data[..Layout::LEN - 1], OwnerKind::MlDsa44), Err(OwnerKeyError::Partial));

        let ed25519 = [&OwnerKeyHeaderV1::new(0).to_bytes()[..], &[3; 32]].concat();
        assert_eq!(owned_bunkers(&ed25519, OwnerKind::Ed25519), Ok([Address([3; 32])].as_slice()));
        assert_eq!(owner_key_len(OwnerKind::Ed25519, 1), Some(ed25519.len()));
        assert_eq!(owned_bunkers(&ed25519[..8], OwnerKind::Ed25519), Ok([].as_slice()));
    }

    #[test]
    fn a_partial_account_another_kind_or_a_reserved_byte_fails() {
        let mut data = vec![0; Layout::LEN];
        data[..8].copy_from_slice(&OwnerKeyHeaderV1::new(MlDsa44::KIND).to_bytes());

        assert_eq!(OwnerKey::<MlDsa44>::parse(&data[..Layout::LEN - 1]).err(), Some(OwnerKeyError::Partial));
        data[1] = 0;
        assert_eq!(OwnerKey::<MlDsa44>::parse(&data).err(), Some(OwnerKeyError::WrongKind));
        data[1] = MlDsa44::KIND;
        data[7] = 1;
        assert_eq!(OwnerKey::<MlDsa44>::parse(&data).err(), Some(OwnerKeyError::WrongHeader));
        data[7] = 0;
        data[0] = 2;
        assert_eq!(OwnerKey::<MlDsa44>::parse(&data).err(), Some(OwnerKeyError::WrongHeader));
    }

    proptest! {
        #[test]
        fn any_bytes_parse_without_a_panic(data in proptest::collection::vec(any::<u8>(), 0..64)) {
            let _ = OwnerKeyHeaderV1::parse(&data);
            let _ = OwnerKey::<MlDsa44>::parse(&data);
            let _ = owned_bunkers(&data, OwnerKind::Ed25519);
            let _ = owned_bunkers(&data, OwnerKind::MlDsa44);
        }

        /// Every list of an Ed25519 key account reads back as the same addresses.
        #[test]
        fn every_list_round_trips(bunkers in proptest::collection::vec(any::<[u8; 32]>(), 0..8)) {
            let data = [&OwnerKeyHeaderV1::new(0).to_bytes()[..], &bunkers.concat()].concat();
            let listed = owned_bunkers(&data, OwnerKind::Ed25519).unwrap();

            prop_assert_eq!(listed.iter().map(|bunker| bunker.0).collect::<alloc::vec::Vec<_>>(), bunkers);
        }

        #[test]
        fn every_header_round_trips(kind in any::<u8>()) {
            let header = OwnerKeyHeaderV1::new(kind);

            prop_assert_eq!(OwnerKeyHeaderV1::parse(&header.to_bytes()), Ok(header));
        }
    }
}
