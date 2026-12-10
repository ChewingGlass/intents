//! The bunker and wallet lookup layouts before create-key addresses. Only the temporary migration
//! instructions read them, and the module goes away with those instructions.
//!
//! An old bunker sits at `PDA["bunker", owner]` and holds the owner at offset 0. The new layout keeps
//! the `BunkerV1` discriminator, so [`LegacyBunker::parse`] knows an old bunker by its length and its
//! address. The new header grows by a length that is not a multiple of [`SCOPE_ENTRY_LEN`], so no
//! new bunker has the length of an old one. The migration records its step in the first reserved
//! bytes of the old header: the new bunker's address, then whether a token sweep ran.

use anchor_lang::bytemuck::{self, Pod, Zeroable};
use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{LegacyScopeMode, MessageAge, ScopeEntry, SCOPE_ENTRY_LEN};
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
const LEGACY_RESERVED_LEN: usize = 38;
pub(crate) const LEGACY_BUNKER_SEED: &[u8] = b"bunker";
pub(crate) const LEGACY_VAULT_SEED: &[u8] = b"vault";
pub(crate) const LEGACY_LOOKUP_SEED: &[u8] = b"wallet";

/// The header of an old bunker after the discriminator, as main held it before create-key
/// addresses. `migrated_to` and `swept` were the first 33 of 71 reserved bytes, which main required
/// to be zero.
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
    swept: u8,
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
    assert!(core::mem::offset_of!(LegacyBunkerHeader, swept) == 361);
    assert!(core::mem::offset_of!(LegacyBunkerHeader, reserved) == 362);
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

/// The migration's step for an old bunker, from `migrated_to` and `swept`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LegacyMigration {
    NotMigrated,
    /// `migrate_bunker` created the new bunker at this address.
    Migrated(Address),
    /// `migrate_vault_tokens` ran at least once for the new bunker at this address.
    Swept(Address),
}

impl LegacyMigration {
    fn read(header: &LegacyBunkerHeader) -> core::result::Result<Self, LegacyError> {
        let to = Address::new_from_array(header.migrated_to);
        match (header.migrated_to == [0; 32], header.swept) {
            (true, 0) => Ok(Self::NotMigrated),
            (false, 0) => Ok(Self::Migrated(to)),
            (false, 1) => Ok(Self::Swept(to)),
            (true, _) | (false, _) => Err(LegacyError::BadHeader),
        }
    }

    /// A step only moves forward, and never to another new bunker. A sweep can repeat.
    fn may_become(self, next: Self) -> bool {
        match (self, next) {
            (Self::NotMigrated, Self::Migrated(_)) => true,
            (Self::Migrated(before) | Self::Swept(before), Self::Swept(after)) => before == after,
            (Self::NotMigrated | Self::Migrated(_) | Self::Swept(_), _) => false,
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
    /// The migration is at another step, or names another new bunker.
    WrongMigration,
}

impl From<LegacyError> for Error {
    fn from(error: LegacyError) -> Self {
        match error {
            LegacyError::NotLegacy | LegacyError::BadHeader | LegacyError::BadLength => {
                BunkerError::WrongVersion.into()
            }
            LegacyError::WrongAddress => BunkerError::WrongAccount.into(),
            LegacyError::WrongMigration => BunkerError::WrongMigration.into(),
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
    migration: LegacyMigration,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<LegacyBunker<'_>>() == 64);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<LegacyBunker<'_>>() == 52);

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
        let scope_mode = LegacyScopeMode::try_from(header.scope_mode).map_err(|_| LegacyError::BadHeader)?;
        let migration = LegacyMigration::read(header)?;
        let maximum =
            MessageAge::try_from(u32::from_le_bytes(header.max_message_age)).map_err(|_| LegacyError::BadHeader)?;
        if header.version != LEGACY_VERSION || header.reserved != [0; LEGACY_RESERVED_LEN] {
            return Err(LegacyError::BadHeader);
        }

        let entries = entries(rest)?;
        let seeds: [&[u8]; 3] = [LEGACY_BUNKER_SEED, &header.owner, core::slice::from_ref(&header.bump)];
        anchor_lang::cpi::verify_program_address(&seeds, &crate::ID, address).map_err(|_| LegacyError::WrongAddress)?;

        Ok(Self { header, entries, owner_kind, scope_mode, maximum, migration })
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

    pub(crate) fn migration(&self) -> LegacyMigration {
        self.migration
    }

    /// The old vault, at `PDA["vault", owner]`.
    pub(crate) fn vault(&self) -> core::result::Result<Address, LegacyError> {
        let seeds: [&[u8]; 3] = [LEGACY_VAULT_SEED, &self.header.owner, core::slice::from_ref(&self.header.vault_bump)];

        anchor_lang::cpi::create_program_address(&seeds, &crate::ID).map_err(|_| LegacyError::BadHeader)
    }
}

/// Moves the old bunker at `address` to the migration step `next`.
pub(crate) fn record_migration(
    address: &Address,
    data: &mut [u8],
    next: LegacyMigration,
) -> core::result::Result<(), LegacyError> {
    let current = LegacyBunker::parse(address, data)?.migration;
    if !current.may_become(next) {
        return Err(LegacyError::WrongMigration);
    }

    let header = data.get_mut(8..8 + LEGACY_HEADER_LEN).ok_or(LegacyError::NotLegacy)?;
    let header: &mut LegacyBunkerHeader = bytemuck::try_from_bytes_mut(header).map_err(|_| LegacyError::NotLegacy)?;
    (header.migrated_to, header.swept) = match next {
        LegacyMigration::NotMigrated => ([0; 32], 0),
        LegacyMigration::Migrated(to) => (to.to_bytes(), 0),
        LegacyMigration::Swept(to) => (to.to_bytes(), 1),
    };

    Ok(())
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

/// The proof that an account is the old wallet lookup of a [`LegacyBunker`]'s vault, at
/// `PDA["wallet", vault]`. The migration only closes it, so it holds no values.
#[derive(Clone, Copy)]
pub(crate) struct LegacyWalletLookup {
    _parsed: (),
}

const _: () = assert!(core::mem::size_of::<LegacyWalletLookup>() == 0);

impl LegacyWalletLookup {
    pub(crate) fn parse(
        bunker: &LegacyBunker<'_>,
        address: &Address,
        data: &[u8],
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

        Ok(Self { _parsed: () })
    }
}

#[cfg(test)]
mod tests;
