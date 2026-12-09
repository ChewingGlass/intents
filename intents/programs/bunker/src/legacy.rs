//! The bunker and wallet lookup layouts before create-key addresses. Only the temporary migration
//! instructions read them, and the module goes away with those instructions.
//!
//! An old bunker sits at `PDA["bunker", owner]` and holds the owner at offset 0. The new layout keeps
//! the `BunkerV1` discriminator, so [`LegacyBunker::parse`] knows an old bunker by its length and its
//! address. The new header grows by a length that is not a multiple of [`SCOPE_ENTRY_LEN`], so no
//! new bunker has the length of an old one. The migration writes the new bunker's address into the
//! first reserved bytes of the old header, as `migrated_to`.

use anchor_lang::bytemuck::{self, Pod, Zeroable};
use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{MessageAge, ScopeEntry, SCOPE_ENTRY_LEN};
use sdp_intents_owner_schemes::OwnerKind;

use crate::BunkerError;

/// The first 8 bytes of the SHA-256 of `account:BunkerV1`. The new layout keeps them.
pub(crate) const LEGACY_BUNKER_DISCRIMINATOR: [u8; 8] = [43, 55, 130, 109, 230, 79, 47, 63];
/// The first 8 bytes of the SHA-256 of `account:WalletLookupV1`. The new layout keeps them.
pub(crate) const LEGACY_LOOKUP_DISCRIMINATOR: [u8; 8] = [125, 129, 197, 58, 215, 43, 36, 153];
pub(crate) const LEGACY_HEADER_LEN: usize = 400;
pub(crate) const LEGACY_LOOKUP_LEN: usize = 48;
const LEGACY_VERSION: u8 = 1;
const LEGACY_LANES: usize = 8;
const LEGACY_RESERVED_LEN: usize = 39;
const LEGACY_BUNKER_SEED: &[u8] = b"bunker";
const LEGACY_VAULT_SEED: &[u8] = b"vault";
const LEGACY_LOOKUP_SEED: &[u8] = b"wallet";

/// The header of an old bunker after the discriminator, as main held it before create-key
/// addresses. `migrated_to` was the first 32 of 71 reserved bytes, which main required to be zero.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct LegacyBunkerHeader {
    owner: [u8; 32],
    version: u8,
    owner_kind: u8,
    epoch: [u8; 32],
    lanes: [[u8; 32]; LEGACY_LANES],
    bump: u8,
    vault_bump: u8,
    scope_mode: u8,
    max_message_age: [u8; 4],
    migrated_to: [u8; 32],
    reserved: [u8; LEGACY_RESERVED_LEN],
}

/// The old wallet lookup after the discriminator. It maps a vault to its owner.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LegacyWalletLookupV1 {
    version: u8,
    owner: [u8; 32],
    bump: u8,
    reserved: [u8; 6],
}

const _: () = {
    assert!(core::mem::size_of::<LegacyBunkerHeader>() == LEGACY_HEADER_LEN);
    assert!(core::mem::align_of::<LegacyBunkerHeader>() == 1);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, owner) == 0);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, version) == 32);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, owner_kind) == 33);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, epoch) == 34);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, lanes) == 66);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, bump) == 322);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, vault_bump) == 323);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, scope_mode) == 324);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, max_message_age) == 325);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, migrated_to) == 329);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, reserved) == 361);
    assert!(core::mem::size_of::<LegacyWalletLookupV1>() == LEGACY_LOOKUP_LEN - 8);
    assert!(core::mem::align_of::<LegacyWalletLookupV1>() == 1);
    assert!(core::mem::offset_of!(LegacyWalletLookupV1, version) == 0);
    assert!(core::mem::offset_of!(LegacyWalletLookupV1, owner) == 1);
    assert!(core::mem::offset_of!(LegacyWalletLookupV1, bump) == 33);
    assert!(core::mem::offset_of!(LegacyWalletLookupV1, reserved) == 34);
    assert!(SCOPE_ENTRY_LEN == 128);
    assert!(core::mem::size_of::<ScopeEntry>() == SCOPE_ENTRY_LEN);
    assert!(core::mem::align_of::<ScopeEntry>() == 1);
    assert!(core::mem::offset_of!(ScopeEntry, kind) == 0);
    assert!(core::mem::offset_of!(ScopeEntry, key) == 1);
    assert!(core::mem::offset_of!(ScopeEntry, name_len) == 33);
    assert!(core::mem::offset_of!(ScopeEntry, name) == 34);
};

/// The scope modes of the old layout, by their stored byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LegacyScopeMode {
    Open,
    Scoped,
    NarrowOnly,
    Frozen,
}

impl TryFrom<u8> for LegacyScopeMode {
    type Error = LegacyError;

    fn try_from(byte: u8) -> core::result::Result<Self, LegacyError> {
        match byte {
            0 => Ok(Self::Open),
            1 => Ok(Self::Scoped),
            2 => Ok(Self::NarrowOnly),
            3 => Ok(Self::Frozen),
            _ => Err(LegacyError::BadHeader),
        }
    }
}

/// Why an account is not an old bunker or an old wallet lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LegacyError {
    /// Another discriminator, or too few bytes for the header.
    NotLegacy,
    /// A version, owner kind, scope mode or message age that the old layout does not define, or a
    /// reserved byte that is not zero.
    BadHeader,
    /// A length that does not hold exactly the scope's entries, or entries out of key order.
    BadLength,
    /// The account is not at the address that its owner and bump derive.
    WrongAddress,
}

impl From<LegacyError> for Error {
    fn from(error: LegacyError) -> Self {
        match error {
            LegacyError::NotLegacy | LegacyError::BadHeader | LegacyError::BadLength => {
                BunkerError::WrongVersion.into()
            }
            LegacyError::WrongAddress => BunkerError::WrongAccount.into(),
        }
    }
}

/// An old bunker that [`LegacyBunker::parse`] checked. It holds references into the bytes.
#[derive(Clone, Copy)]
pub(crate) struct LegacyBunker<'a> {
    header: &'a LegacyBunkerHeader,
    entries: &'a [ScopeEntry],
    owner_kind: OwnerKind,
    scope_mode: LegacyScopeMode,
    maximum: MessageAge,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<LegacyBunker<'_>>() == 32);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<LegacyBunker<'_>>() == 20);

impl<'a> LegacyBunker<'a> {
    /// The old bunker that `data` holds at `address`. The `Accounts` struct checks the account's owner.
    pub(crate) fn parse(address: &Address, data: &'a [u8]) -> core::result::Result<Self, LegacyError> {
        let (discriminator, rest) = data.split_first_chunk::<8>().ok_or(LegacyError::NotLegacy)?;
        let (header, rest) = rest.split_first_chunk::<LEGACY_HEADER_LEN>().ok_or(LegacyError::NotLegacy)?;
        if *discriminator != LEGACY_BUNKER_DISCRIMINATOR {
            return Err(LegacyError::NotLegacy);
        }

        let header: &LegacyBunkerHeader = bytemuck::try_from_bytes(header).map_err(|_| LegacyError::NotLegacy)?;
        let owner_kind = OwnerKind::try_from(header.owner_kind).map_err(|_| LegacyError::BadHeader)?;
        let scope_mode = LegacyScopeMode::try_from(header.scope_mode)?;
        let maximum =
            MessageAge::try_from(u32::from_le_bytes(header.max_message_age)).map_err(|_| LegacyError::BadHeader)?;
        if header.version != LEGACY_VERSION || header.reserved != [0; LEGACY_RESERVED_LEN] {
            return Err(LegacyError::BadHeader);
        }

        let entries = entries(rest)?;
        let seeds: [&[u8]; 3] = [LEGACY_BUNKER_SEED, &header.owner, core::slice::from_ref(&header.bump)];
        anchor_lang::cpi::verify_program_address(&seeds, &crate::ID, address).map_err(|_| LegacyError::WrongAddress)?;

        Ok(Self { header, entries, owner_kind, scope_mode, maximum })
    }

    /// The Ed25519 key, or the SHA-256 of a stored ML-DSA-44 key.
    pub(crate) fn owner(&self) -> Address {
        Address::new_from_array(self.header.owner)
    }

    pub(crate) fn owner_kind(&self) -> OwnerKind {
        self.owner_kind
    }

    pub(crate) fn scope_mode(&self) -> LegacyScopeMode {
        self.scope_mode
    }

    /// The scope's entries, sorted by key.
    pub(crate) fn entries(&self) -> &'a [ScopeEntry] {
        self.entries
    }

    pub(crate) fn maximum(&self) -> MessageAge {
        self.maximum
    }

    /// The new bunker that the migration created, or `None` before the migration.
    pub(crate) fn migrated_to(&self) -> Option<Address> {
        (self.header.migrated_to != [0; 32]).then(|| Address::new_from_array(self.header.migrated_to))
    }

    /// The old vault, at `PDA["vault", owner]`.
    pub(crate) fn vault(&self) -> core::result::Result<Address, LegacyError> {
        let seeds: [&[u8]; 3] = [LEGACY_VAULT_SEED, &self.header.owner, core::slice::from_ref(&self.header.vault_bump)];

        anchor_lang::cpi::create_program_address(&seeds, &crate::ID).map_err(|_| LegacyError::BadHeader)
    }
}

/// The count and the entries after the header. Their length must hold exactly `count` entries.
fn entries(rest: &[u8]) -> core::result::Result<&[ScopeEntry], LegacyError> {
    let (count, entries) = rest.split_first_chunk::<4>().ok_or(LegacyError::BadLength)?;
    let count = usize::try_from(u32::from_le_bytes(*count)).map_err(|_| LegacyError::BadLength)?;
    let entries: &[ScopeEntry] = bytemuck::try_cast_slice(entries).map_err(|_| LegacyError::BadLength)?;
    if entries.len() != count || !entries.is_sorted_by(|before, after| before.key < after.key) {
        return Err(LegacyError::BadLength);
    }

    Ok(entries)
}

/// An old wallet lookup of a [`LegacyBunker`]'s vault, at `PDA["wallet", vault]`.
#[derive(Clone, Copy)]
pub(crate) struct LegacyWalletLookup<'a> {
    stored: &'a LegacyWalletLookupV1,
}

const _: () = assert!(core::mem::size_of::<LegacyWalletLookup<'_>>() == core::mem::size_of::<usize>());

impl<'a> LegacyWalletLookup<'a> {
    pub(crate) fn parse(
        bunker: &LegacyBunker<'_>,
        address: &Address,
        data: &'a [u8],
    ) -> core::result::Result<Self, LegacyError> {
        let (discriminator, rest) = data.split_first_chunk::<8>().ok_or(LegacyError::NotLegacy)?;
        if *discriminator != LEGACY_LOOKUP_DISCRIMINATOR {
            return Err(LegacyError::NotLegacy);
        }

        let stored: &LegacyWalletLookupV1 = bytemuck::try_from_bytes(rest).map_err(|_| LegacyError::BadLength)?;
        if stored.version != LEGACY_VERSION || stored.reserved != [0; 6] {
            return Err(LegacyError::BadHeader);
        }

        let vault = bunker.vault()?;
        let seeds: [&[u8]; 3] = [LEGACY_LOOKUP_SEED, vault.as_ref(), core::slice::from_ref(&stored.bump)];
        let derived = anchor_lang::cpi::verify_program_address(&seeds, &crate::ID, address);
        if derived.is_err() || stored.owner != bunker.header.owner {
            return Err(LegacyError::WrongAddress);
        }

        Ok(Self { stored })
    }

    pub(crate) fn owner(&self) -> Address {
        Address::new_from_array(self.stored.owner)
    }
}

#[cfg(test)]
mod tests;
