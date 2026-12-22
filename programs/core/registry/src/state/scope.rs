//! A wallet's scope and the scope defaults, in the layouts of `intents_spec::registry::scope`.

use anchor_lang::accounts::{Slab, SlabSchema};
use anchor_lang::prelude::*;
use anchor_lang::AccountRealloc;
use bytemuck::{Pod, Zeroable};
use intents_spec::registry::scope::{
    Enforcement, Scope, ScopeDefaults, ScopeDefaultsHeader, ScopeEntry, ScopeHeader, ScopeLock,
    SCOPE_DEFAULTS_DISCRIMINATOR, SCOPE_DISCRIMINATOR,
};
use intents_spec::wire::Checked;
use intents_spec::SpecError;

use crate::error::RegistryError;
use crate::state::spec_header::{SpecHeader, SpecLayout};

pub type ScopeAccount = Slab<SpecHeader<ScopeHeader>, ScopeEntry>;
pub type ScopeDefaultsAccount = Slab<SpecHeader<ScopeDefaultsHeader>, ScopeEntry>;

impl SpecLayout for ScopeHeader {
    const DISCRIMINATOR: &'static [u8] = &SCOPE_DISCRIMINATOR;
    const REFUSAL: RegistryError = RegistryError::InvalidScope;

    fn check(data: &[u8]) -> core::result::Result<(), SpecError> {
        Scope::parse(data).map(drop)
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

/// The bytes of a scope or of the scope defaults with `entries` entries.
pub fn space<H: SlabSchema + Pod + Zeroable>(entries: usize) -> Result<usize> {
    Slab::<H, ScopeEntry>::try_space_for(u32::try_from(entries).map_err(|_| RegistryError::InvalidScope)?)
}

/// Sorts `entries`, and refuses two equal entries.
pub fn sort_unique(entries: &mut [ScopeEntry]) -> Result<()> {
    entries.sort_unstable_by(ScopeEntry::compare);
    let unique = entries.windows(2).all(|pair| matches!(pair, [left, right] if left.compare(right).is_lt()));
    require!(unique, RegistryError::InvalidScope);

    Ok(())
}

/// Replaces the entries of `account`. `payer` pays for a larger account and takes the rent of a smaller one.
pub fn set_entries<H: SlabSchema + Pod + Zeroable>(
    account: &mut Slab<H, ScopeEntry>,
    entries: &mut [ScopeEntry],
    payer: &Signer,
) -> Result<()> {
    sort_unique(entries)?;
    account.realloc_account(space::<H>(entries.len())?, *payer.account(), false)?;
    account.clear();

    entries.iter().try_for_each(|entry| account.try_push(*entry))
}
