//! A bunker's account (`programs/bunker`): an 8-byte discriminator, the `BunkerV1` header, a `u32`
//! count, then the scope's entries. The program asserts each offset here at compile time, and every
//! off-chain reader of a bunker's bytes parses them with [`BunkerAccount::parse`].
//!
//! The account is at the PDA of [`crate::BUNKER_SEED`] and the create key. No address derives from
//! the owner, so `owner` can change.

#[cfg(not(target_os = "solana"))]
use alloc::vec::Vec;

use bytemuck::{Pod, Zeroable};
#[cfg(not(target_os = "solana"))]
use sdp_intents_owner_schemes::OwnerKind;
use sdp_intents_spec::Address;

#[cfg(not(target_os = "solana"))]
use crate::nonce::BunkerNonces;
use crate::nonce::LANES;
#[cfg(not(target_os = "solana"))]
use crate::policy::MessageAge;
use crate::scope::SCOPE_ENTRY_LEN;
#[cfg(not(target_os = "solana"))]
use crate::scope::{ScopeEntry, ScopeMode, StoredScope};

/// The first 8 bytes of the SHA-256 of `account:BunkerV1`, which Anchor writes before the header.
pub const BUNKER_DISCRIMINATOR: [u8; 8] = [43, 55, 130, 109, 230, 79, 47, 63];
pub const BUNKER_VERSION: u8 = 1;

/// Where `BunkerV1` holds each field, and the size of that header, all without the discriminator.
pub const BUNKER_VERSION_OFFSET: usize = 32;
pub const BUNKER_OWNER_KIND_OFFSET: usize = 33;
pub const BUNKER_EPOCH_OFFSET: usize = 34;
pub const BUNKER_LANES_OFFSET: usize = 66;
pub const BUNKER_BUMP_OFFSET: usize = 322;
pub const BUNKER_SCOPE_MODE_OFFSET: usize = 323;
pub const BUNKER_MAXIMUM_AGE_OFFSET: usize = 324;
pub const BUNKER_CREATE_KEY_OFFSET: usize = 328;
pub const BUNKER_CONFIG_AUTHORITY_OFFSET: usize = 360;
pub const BUNKER_OWNER_PROPOSAL_OFFSET: usize = 392;
pub const BUNKER_RESERVED_OFFSET: usize = 424;
/// The parser requires each reserved byte to be zero.
pub const BUNKER_RESERVED_LEN: usize = 7;
pub const BUNKER_HEADER_LEN: usize = 431;
/// The header before `create_key`, whose accounts have the same discriminator.
const OLD_BUNKER_HEADER_LEN: usize = 400;

/// The header of a bunker's account as its bytes hold it. Only [`BunkerAccount::parse`] says that
/// the values are ones that version 1 defines.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct BunkerHeaderV1 {
    pub owner: [u8; 32],
    pub version: u8,
    pub owner_kind: u8,
    pub epoch: [u8; 32],
    pub lanes: [[u8; 32]; LANES],
    pub bump: u8,
    pub scope_mode: u8,
    /// The seconds of a [`MessageAge`], little-endian.
    pub max_message_age: [u8; 4],
    /// The key that signed `open`. The account's seeds name it, and it never changes.
    pub create_key: [u8; 32],
    /// A [`ConfigAuthority`], as [`ConfigAuthority::read`] reads it.
    pub config_authority: [u8; 32],
    /// The [`crate::OwnerProposal::commitment`] of the pending owner, or zero bytes for none.
    pub owner_proposal: [u8; 32],
    pub reserved: [u8; BUNKER_RESERVED_LEN],
}

const _: () = {
    assert!(core::mem::size_of::<BunkerHeaderV1>() == BUNKER_HEADER_LEN);
    assert!(core::mem::align_of::<BunkerHeaderV1>() == 1);
    assert!(core::mem::offset_of!(BunkerHeaderV1, owner) == 0);
    assert!(core::mem::offset_of!(BunkerHeaderV1, version) == BUNKER_VERSION_OFFSET);
    assert!(core::mem::offset_of!(BunkerHeaderV1, owner_kind) == BUNKER_OWNER_KIND_OFFSET);
    assert!(core::mem::offset_of!(BunkerHeaderV1, epoch) == BUNKER_EPOCH_OFFSET);
    assert!(core::mem::offset_of!(BunkerHeaderV1, lanes) == BUNKER_LANES_OFFSET);
    assert!(core::mem::offset_of!(BunkerHeaderV1, bump) == BUNKER_BUMP_OFFSET);
    assert!(core::mem::offset_of!(BunkerHeaderV1, scope_mode) == BUNKER_SCOPE_MODE_OFFSET);
    assert!(core::mem::offset_of!(BunkerHeaderV1, max_message_age) == BUNKER_MAXIMUM_AGE_OFFSET);
    assert!(core::mem::offset_of!(BunkerHeaderV1, create_key) == BUNKER_CREATE_KEY_OFFSET);
    assert!(core::mem::offset_of!(BunkerHeaderV1, config_authority) == BUNKER_CONFIG_AUTHORITY_OFFSET);
    assert!(core::mem::offset_of!(BunkerHeaderV1, owner_proposal) == BUNKER_OWNER_PROPOSAL_OFFSET);
    assert!(core::mem::offset_of!(BunkerHeaderV1, reserved) == BUNKER_RESERVED_OFFSET);
    assert!(BUNKER_RESERVED_OFFSET + BUNKER_RESERVED_LEN == BUNKER_HEADER_LEN);
    // An account of the old header then never holds a whole count of entries, so the parser
    // refuses it and never reads it with fewer entries.
    assert!(!(BUNKER_HEADER_LEN - OLD_BUNKER_HEADER_LEN).is_multiple_of(SCOPE_ENTRY_LEN));
};

/// Who calls the bunker's admin instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigAuthority {
    /// A vault of the bunker, through an admin intent that the owner signs.
    Owner,
    /// This key, as a signer of the transaction. An admin intent that the owner signs then refuses.
    Key(Address),
}

impl ConfigAuthority {
    /// Zero bytes are [`Self::Owner`]. The zero address is the System program, which never signs.
    pub fn read(stored: &[u8; 32]) -> Self {
        match *stored == [0; 32] {
            true => Self::Owner,
            false => Self::Key(Address(*stored)),
        }
    }

    /// The authority of `key`, or `None` for the zero address, which would read back as the owner.
    pub fn of(key: Option<Address>) -> Option<Self> {
        match key {
            None => Some(Self::Owner),
            Some(key) if key.0 == [0; 32] => None,
            Some(key) => Some(Self::Key(key)),
        }
    }

    pub fn stored(self) -> [u8; 32] {
        match self {
            Self::Owner => [0; 32],
            Self::Key(key) => key.0,
        }
    }
}

#[cfg(not(target_os = "solana"))]
impl BunkerHeaderV1 {
    /// A version 1 header of `owner` with zero nonces and bump, an open scope, the default message
    /// age and no config authority.
    pub fn new(owner: &Address, owner_kind: OwnerKind, create_key: &Address) -> Self {
        Self {
            owner: owner.0,
            version: BUNKER_VERSION,
            owner_kind: owner_kind.get(),
            scope_mode: ScopeMode::Open.get(),
            max_message_age: MessageAge::DEFAULT.to_le_bytes(),
            create_key: create_key.0,
            ..Zeroable::zeroed()
        }
    }

    /// The account's data with this header and `entries`: the discriminator, the header, the count
    /// and the entries.
    pub fn account_data(&self, entries: &[ScopeEntry]) -> Option<Vec<u8>> {
        let count = u32::try_from(entries.len()).ok()?.to_le_bytes();

        Some([&BUNKER_DISCRIMINATOR, bytemuck::bytes_of(self), &count, bytemuck::cast_slice(entries)].concat())
    }
}

/// Why bytes are not a bunker's account.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BunkerAccountError {
    /// Another discriminator, or too few bytes for the header.
    NotABunker,
    /// A version, owner kind, scope mode or message age that version 1 does not define, or a
    /// reserved byte that is not zero.
    BadHeader,
    /// A length that does not hold exactly the scope's count of entries.
    BadLength,
}

/// A bunker's account that [`BunkerAccount::parse`] checked. It holds references into the bytes.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug)]
pub struct BunkerAccount<'a> {
    header: &'a BunkerHeaderV1,
    entries: &'a [ScopeEntry],
    owner_kind: OwnerKind,
    scope_mode: ScopeMode,
    maximum: MessageAge,
}

#[cfg(not(target_os = "solana"))]
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<BunkerAccount<'_>>() == 32);
#[cfg(not(target_os = "solana"))]
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<BunkerAccount<'_>>() == 20);

#[cfg(not(target_os = "solana"))]
impl<'a> BunkerAccount<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, BunkerAccountError> {
        let (discriminator, rest) = data.split_first_chunk::<8>().ok_or(BunkerAccountError::NotABunker)?;
        let (header, rest) = rest.split_first_chunk::<BUNKER_HEADER_LEN>().ok_or(BunkerAccountError::NotABunker)?;
        if *discriminator != BUNKER_DISCRIMINATOR {
            return Err(BunkerAccountError::NotABunker);
        }

        let header: &BunkerHeaderV1 = bytemuck::try_from_bytes(header).map_err(|_| BunkerAccountError::NotABunker)?;
        let owner_kind = OwnerKind::try_from(header.owner_kind).map_err(|_| BunkerAccountError::BadHeader)?;
        let scope_mode = ScopeMode::try_from(header.scope_mode).map_err(|_| BunkerAccountError::BadHeader)?;
        let maximum = MessageAge::try_from(u32::from_le_bytes(header.max_message_age))
            .map_err(|_| BunkerAccountError::BadHeader)?;
        if header.version != BUNKER_VERSION || header.reserved != [0; BUNKER_RESERVED_LEN] {
            return Err(BunkerAccountError::BadHeader);
        }

        let (count, entries) = rest.split_first_chunk::<4>().ok_or(BunkerAccountError::BadLength)?;
        let count = usize::try_from(u32::from_le_bytes(*count)).map_err(|_| BunkerAccountError::BadLength)?;
        let entries: &[ScopeEntry] = bytemuck::try_cast_slice(entries).map_err(|_| BunkerAccountError::BadLength)?;
        if entries.len() != count {
            return Err(BunkerAccountError::BadLength);
        }

        Ok(Self { header, entries, owner_kind, scope_mode, maximum })
    }

    pub fn header(&self) -> &'a BunkerHeaderV1 {
        self.header
    }

    /// The Ed25519 key, or the SHA-256 of a stored key.
    pub fn owner(&self) -> Address {
        Address(self.header.owner)
    }

    pub fn owner_kind(&self) -> OwnerKind {
        self.owner_kind
    }

    pub fn create_key(&self) -> Address {
        Address(self.header.create_key)
    }

    pub fn config_authority(&self) -> ConfigAuthority {
        ConfigAuthority::read(&self.header.config_authority)
    }

    /// The commitment of the pending owner proposal, or `None` when the bunker holds none.
    pub fn owner_proposal(&self) -> Option<[u8; 32]> {
        (self.header.owner_proposal != [0; 32]).then_some(self.header.owner_proposal)
    }

    pub fn nonces(&self) -> BunkerNonces {
        BunkerNonces { epoch: self.header.epoch, lanes: self.header.lanes }
    }

    pub fn maximum(&self) -> MessageAge {
        self.maximum
    }

    pub fn scope(&self) -> StoredScope<'a> {
        StoredScope { mode: self.scope_mode, entries: self.entries }
    }
}

#[cfg(test)]
mod tests {
    use alloc::format;

    use proptest::prelude::*;

    use super::*;
    use crate::scope::SCOPE_NAME_CAPACITY;
    use crate::{bunker_account_len, LONGEST_MAXIMUM_SECONDS, SHORTEST_MAXIMUM_SECONDS};

    fn header() -> BunkerHeaderV1 {
        BunkerHeaderV1 {
            owner: [3; 32],
            version: BUNKER_VERSION,
            owner_kind: 1,
            epoch: [4; 32],
            lanes: [[5; 32]; LANES],
            bump: 254,
            scope_mode: 1,
            max_message_age: 86_400u32.to_le_bytes(),
            create_key: [6; 32],
            config_authority: [9; 32],
            owner_proposal: [8; 32],
            reserved: [0; BUNKER_RESERVED_LEN],
        }
    }

    #[test]
    fn the_header_after_the_discriminator_names_each_field() {
        let data = header().account_data(&[]).unwrap();
        let account = BunkerAccount::parse(&data).unwrap();

        assert_eq!(data.len(), bunker_account_len(0).unwrap());
        assert_eq!(data.get(8 + BUNKER_OWNER_KIND_OFFSET), Some(&1));
        assert_eq!(account.owner(), Address([3; 32]));
        assert_eq!(account.owner_kind(), OwnerKind::MlDsa44);
        assert_eq!(account.create_key(), Address([6; 32]));
        assert_eq!(data.get(8 + BUNKER_CREATE_KEY_OFFSET), Some(&6));
        assert_eq!(account.config_authority(), ConfigAuthority::Key(Address([9; 32])));
        assert_eq!(data.get(8 + BUNKER_CONFIG_AUTHORITY_OFFSET), Some(&9));
        assert_eq!(account.owner_proposal(), Some([8; 32]));
        assert_eq!(data.get(8 + BUNKER_OWNER_PROPOSAL_OFFSET), Some(&8));
        assert_eq!(account.nonces(), BunkerNonces { epoch: [4; 32], lanes: [[5; 32]; LANES] });
        assert_eq!(account.maximum().seconds(), 86_400);
        assert_eq!(account.scope().mode, ScopeMode::Scoped);
    }

    /// Each header value that version 1 does not define refuses, and so does another discriminator.
    #[test]
    fn a_value_outside_version_1_refuses() {
        let refused = |change: fn(&mut BunkerHeaderV1)| {
            let mut changed = header();
            change(&mut changed);
            BunkerAccount::parse(&changed.account_data(&[]).unwrap()).err()
        };

        assert_eq!(refused(|header| header.version = 2), Some(BunkerAccountError::BadHeader));
        assert_eq!(refused(|header| header.owner_kind = 2), Some(BunkerAccountError::BadHeader));
        assert_eq!(refused(|header| header.scope_mode = 2), Some(BunkerAccountError::BadHeader));
        assert_eq!(refused(|header| header.max_message_age = [0; 4]), Some(BunkerAccountError::BadHeader));
        assert_eq!(refused(|header| header.reserved[6] = 1), Some(BunkerAccountError::BadHeader));

        let mut data = header().account_data(&[]).unwrap();
        data[..8].copy_from_slice(&[197, 31, 66, 241, 185, 128, 178, 110]);
        assert_eq!(BunkerAccount::parse(&data).err(), Some(BunkerAccountError::NotABunker));
    }

    /// A devnet bunker holds zero bytes in place of the proposal, which reads as none.
    #[test]
    fn zero_bytes_are_no_owner_proposal() {
        let data = BunkerHeaderV1 { owner_proposal: [0; 32], ..header() }.account_data(&[]).unwrap();

        assert_eq!(BunkerAccount::parse(&data).unwrap().owner_proposal(), None);
    }

    /// The ten devnet bunkers hold zero bytes, so they keep the owner as their config authority.
    #[test]
    fn zero_bytes_are_the_owner_and_a_zero_key_refuses() {
        assert_eq!(ConfigAuthority::read(&[0; 32]), ConfigAuthority::Owner);
        assert_eq!(ConfigAuthority::of(None), Some(ConfigAuthority::Owner));
        assert_eq!(ConfigAuthority::of(Some(Address([0; 32]))), None);

        let key = ConfigAuthority::of(Some(Address([5; 32]))).unwrap();
        assert_eq!(key, ConfigAuthority::Key(Address([5; 32])));
        assert_eq!(ConfigAuthority::read(&key.stored()), key);
    }

    fn entry() -> impl Strategy<Value = ScopeEntry> {
        (1u8..4, proptest::array::uniform32(any::<u8>()), 0u8..95).prop_map(|(kind, key, name_len)| ScopeEntry {
            kind,
            key,
            name_len,
            name: [7; SCOPE_NAME_CAPACITY],
        })
    }

    fn valid_header() -> impl Strategy<Value = BunkerHeaderV1> {
        let nonces = (
            proptest::array::uniform32(any::<u8>()),
            proptest::array::uniform8(proptest::array::uniform32(any::<u8>())),
        );
        let fields = (any::<[u8; 32]>(), 0u8..2, nonces, any::<u8>(), 0u8..2, any::<[u8; 32]>());
        let rest = (any::<[u8; 32]>(), any::<[u8; 32]>(), SHORTEST_MAXIMUM_SECONDS..=LONGEST_MAXIMUM_SECONDS);

        (fields, rest).prop_map(
            |(
                (owner, owner_kind, (epoch, lanes), bump, scope_mode, create_key),
                (config_authority, owner_proposal, seconds),
            )| {
                BunkerHeaderV1 {
                    owner,
                    version: BUNKER_VERSION,
                    owner_kind,
                    epoch,
                    lanes,
                    bump,
                    scope_mode,
                    max_message_age: seconds.to_le_bytes(),
                    create_key,
                    config_authority,
                    owner_proposal,
                    reserved: [0; BUNKER_RESERVED_LEN],
                }
            },
        )
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..1_200)) {
            let _ = BunkerAccount::parse(&bytes);
            let with_discriminator = [&BUNKER_DISCRIMINATOR[..], &bytes].concat();
            let _ = BunkerAccount::parse(&with_discriminator);
        }

        /// A valid header and its entries parse back to the same values, and one byte more or less
        /// refuses.
        #[test]
        fn a_valid_account_round_trips(header in valid_header(), entries in proptest::collection::vec(entry(), 0..4)) {
            let data = header.account_data(&entries).unwrap();
            let account = BunkerAccount::parse(&data).unwrap();

            prop_assert_eq!(account.header(), &header);
            prop_assert_eq!(account.scope().entries, entries.as_slice());
            prop_assert_eq!(account.maximum().seconds(), u32::from_le_bytes(header.max_message_age));
            prop_assert_eq!(account.owner_kind().get(), header.owner_kind);
            prop_assert_eq!(account.config_authority().stored(), header.config_authority);
            prop_assert_eq!(Some(data.len()), bunker_account_len(entries.len()));
            let (_, shorter) = data.split_last().unwrap();
            prop_assert_eq!(BunkerAccount::parse(shorter).err(), Some(BunkerAccountError::BadLength));
            let longer = [&data[..], &[0]].concat();
            prop_assert_eq!(BunkerAccount::parse(&longer).err(), Some(BunkerAccountError::BadLength));
        }
    }
}
