use anchor_lang::prelude::*;
use intents_spec::registry::scope::{
    Enforcement, Scope, ScopeDefaults, ScopeGuardsV2, ScopeHeader, ScopeLock, SCOPE_DEFAULTS_SEED, SCOPE_DISCRIMINATOR,
    SCOPE_SEED, SCOPE_VERSION,
};
use intents_spec::wire::{Checked, PodU16, Reserved};

use crate::error::RegistryError;
use crate::instructions::change_scope::{scope_len, write_scope};
use crate::state::scope::ScopeDefaultsAccount;
use crate::state::{owned_data, spec_address};

/// The scope of a wallet that signs through `owner`. The caller picks no entry, lock or authority, so
/// whoever creates the scope creates the one that the owner would create.
#[derive(Accounts)]
pub struct CreateOwnScope {
    #[account(mut)]
    pub payer: Signer,
    /// Address only. It seeds the scope.
    pub owner: UncheckedAccount,
    #[account(seeds = [SCOPE_DEFAULTS_SEED], bump)]
    pub defaults: ScopeDefaultsAccount,
    /// Created here when it is missing. Its size follows the defaults.
    #[account(mut, seeds = [SCOPE_SEED, owner.address().as_ref()], bump)]
    pub scope: UncheckedAccount,
    pub system_program: Program<System>,
}

pub fn create_own_scope(ctx: &mut Context<CreateOwnScope>) -> Result<()> {
    let mut view = *ctx.accounts.scope.account();
    if view.data_len() != 0 || !view.owned_by(&Address::default()) {
        let data = owned_data(&view, &SCOPE_DISCRIMINATOR)?;
        Scope::parse(&data).map_err(|_| RegistryError::InvalidScope)?;

        return Ok(());
    }

    let data = ctx.accounts.defaults.data()?;
    let defaults = ScopeDefaults::parse(&data).map_err(|_| RegistryError::InvalidScope)?;
    let owner = spec_address(ctx.accounts.owner.address());
    let header = ScopeHeader {
        version: SCOPE_VERSION,
        lock: Checked::new(ScopeLock::Editable),
        loosen_delay_hours: PodU16::new(0),
        creator: owner,
        index: PodU16::new(0),
        authority: owner,
        maximum_age: defaults.header.maximum_age,
        entries: defaults.header.entries,
        enforcement: Checked::new(Enforcement::Unenforced),
        reserved: Reserved::ZERO,
        follows: Default::default(),
        guards: ScopeGuardsV2::NONE,
    };
    let seeds = [SCOPE_SEED, ctx.accounts.owner.address().as_ref(), &[ctx.bumps.scope]];
    let size = scope_len(defaults.entries.len())?;
    anchor_lang::create_account_signed(ctx.accounts.payer.account(), &view, size, &crate::ID, &seeds)?;

    write_scope(&mut view, &header, defaults.entries)
}
