//! A wallet's scope and the scope defaults, in the layouts of `intents_spec::registry::scope`.

use anchor_lang::accounts::{Slab, SlabSchema};
use anchor_lang::prelude::*;
use anchor_lang::AccountRealloc;
use bytemuck::{Pod, Zeroable};
use intents_spec::registry::scope::{
    Enforcement, Scope, ScopeDefaults, ScopeDefaultsHeader, ScopeEntry, ScopeGuardsV1, ScopeHeader, ScopeKind,
    ScopeLock, MAX_NEW_SCOPE_ENTRIES, SCOPE_DEFAULTS_DISCRIMINATOR, SCOPE_DEFAULTS_HEADER_LEN, SCOPE_DISCRIMINATOR,
    SCOPE_HEADER_LEN, SCOPE_VERSION,
};
use intents_spec::wire::{Checked, PodU16, PodU32, PodU64};
use intents_spec::{Address as SpecAddress, SpecError};

use crate::error::RegistryError;
use crate::state::spec_header::{SpecHeader, SpecLayout};

pub type ScopeAccount = Slab<SpecHeader<ScopeHeader>, ScopeEntry>;
pub type ScopeDefaultsAccount = Slab<SpecHeader<ScopeDefaultsHeader>, ScopeEntry>;

const _: () = assert!(ScopeAccount::space_for(0) == SCOPE_HEADER_LEN);
const _: () = assert!(ScopeDefaultsAccount::space_for(0) == SCOPE_DEFAULTS_HEADER_LEN);

impl SpecLayout for ScopeHeader {
    const DISCRIMINATOR: &'static [u8] = &SCOPE_DISCRIMINATOR;
    const REFUSAL: RegistryError = RegistryError::InvalidScope;

    fn check(data: &[u8]) -> core::result::Result<(), SpecError> {
        Scope::read(data).map(drop)
    }
}

impl SpecLayout for ScopeDefaultsHeader {
    const DISCRIMINATOR: &'static [u8] = &SCOPE_DEFAULTS_DISCRIMINATOR;
    const REFUSAL: RegistryError = RegistryError::InvalidScope;

    fn check(data: &[u8]) -> core::result::Result<(), SpecError> {
        ScopeDefaults::parse(data).map(drop)
    }
}

impl SpecHeader<ScopeHeader> {
    pub fn authority(&self) -> Address {
        Address::new_from_array(self.authority.0)
    }

    pub fn current_lock(&self) -> Result<ScopeLock> {
        self.lock().map_err(|_| RegistryError::InvalidScope.into())
    }

    /// The header that an update starts from. The authority signs every update, so the scope binds
    /// from now on.
    pub fn enforced(&self) -> ScopeHeader {
        ScopeHeader { enforcement: Checked::new(Enforcement::Enforced), ..self.0 }
    }
}

/// The PDA that a new scope is created at, which its header records.
#[derive(Clone, Copy)]
pub enum ScopePlace {
    /// The own scope PDA of the owner. Only `create_own_scope` creates one.
    Own(SpecAddress),
    Indexed {
        creator: SpecAddress,
        index: u16,
    },
}

/// A scope that follows no scope, names no guard, and has no loosening delay or minimum version age.
pub fn new_scope(
    place: ScopePlace,
    authority: SpecAddress,
    lock: ScopeLock,
    maximum_age: PodU32,
    enforcement: Enforcement,
) -> ScopeHeader {
    let (kind, creator, index) = match place {
        ScopePlace::Own(owner) => (ScopeKind::Own, owner, 0),
        ScopePlace::Indexed { creator, index } => (ScopeKind::Indexed, creator, index),
    };

    ScopeHeader {
        version: SCOPE_VERSION,
        lock: Checked::new(lock),
        loosen_delay_hours: PodU16::new(0),
        creator,
        index: PodU16::new(index),
        authority,
        maximum_age,
        enforcement: Checked::new(enforcement),
        kind: Checked::new(kind),
        follows: Default::default(),
        guards: ScopeGuardsV1::NONE,
        minimum_version_age_seconds: PodU64::new(0),
        minimum_builder_age_slots: PodU64::new(0),
    }
}

/// The bytes of a scope or of the scope defaults with `entries` entries.
pub fn space<H: SlabSchema + Pod + Zeroable>(entries: usize) -> Result<usize> {
    Slab::<H, ScopeEntry>::try_space_for(u32::try_from(entries).map_err(|_| RegistryError::InvalidScope)?)
}

/// The bytes of a new scope of `entries` entries, which one instruction can create.
pub fn new_scope_space(entries: usize) -> Result<usize> {
    require!(entries <= MAX_NEW_SCOPE_ENTRIES, RegistryError::TooManyScopeEntries);

    space::<SpecHeader<ScopeHeader>>(entries)
}

/// Sorts `entries`, and refuses two equal entries.
pub fn sort_unique(entries: &mut [ScopeEntry]) -> Result<()> {
    entries.sort_unstable_by(ScopeEntry::compare);
    require!(sorted_unique(entries), RegistryError::InvalidScope);

    Ok(())
}

fn sorted_unique(entries: &[ScopeEntry]) -> bool {
    entries.windows(2).all(|pair| matches!(pair, [left, right] if left.compare(right).is_lt()))
}

/// Copies the entries of `defaults` into `scope`, which has room for them and holds none. Each entry
/// passes the checks of [`set_entries`] on the way.
pub fn copy_defaults(scope: &mut ScopeAccount, defaults: &ScopeDefaultsAccount) -> Result<()> {
    let entries = defaults.as_slice();
    entries.iter().try_for_each(ScopeEntry::check).map_err(|_| RegistryError::InvalidScope)?;
    require!(sorted_unique(entries), RegistryError::InvalidScope);

    entries.iter().try_for_each(|entry| scope.try_push(*entry))
}

/// Replaces the entries of `account` once each entry passes `ScopeEntry::check`. A load of a scope
/// checks only its header, so this is the one check of a stored entry. `payer` pays for a larger
/// account and takes the rent of a smaller one.
pub fn set_entries<H: SlabSchema + Pod + Zeroable>(
    account: &mut Slab<H, ScopeEntry>,
    entries: &mut [ScopeEntry],
    payer: &Signer,
) -> Result<()> {
    entries.iter().try_for_each(ScopeEntry::check).map_err(|_| RegistryError::InvalidScope)?;
    sort_unique(entries)?;
    account.realloc_account(space::<H>(entries.len())?, *payer.account(), false)?;
    account.clear();

    entries.iter().try_for_each(|entry| account.try_push(*entry))
}
