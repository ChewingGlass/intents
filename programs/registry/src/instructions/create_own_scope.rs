use anchor_lang::prelude::*;
use sdp_intents_spec::scope::{
    Scope, ScopeDefaults, ScopeHeader, ScopeLock, SCOPE_DEFAULTS_DISCRIMINATOR, SCOPE_DEFAULTS_SEED,
    SCOPE_DISCRIMINATOR, SCOPE_SEED, SCOPE_VERSION,
};
use sdp_intents_spec::wire::PodU16;

use crate::error::RegistryError;
use crate::instructions::change_scope::{scope_len, write_scope};
use crate::state::{owned_data, spec_address};

/// The scope of a wallet that signs through `owner`. The caller picks no entry, lock or authority, so
/// whoever creates the scope creates the one that the owner would create.
#[derive(Accounts)]
pub struct CreateOwnScope {
    #[account(mut)]
    pub payer: Signer,
    pub owner: UncheckedAccount,
    #[account(seeds = [SCOPE_DEFAULTS_SEED], bump)]
    pub defaults: UncheckedAccount,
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

    let data = owned_data(ctx.accounts.defaults.account(), &SCOPE_DEFAULTS_DISCRIMINATOR)?;
    let defaults = ScopeDefaults::parse(&data).map_err(|_| RegistryError::InvalidScope)?;
    let owner = spec_address(ctx.accounts.owner.address());
    let header = ScopeHeader {
        version: SCOPE_VERSION,
        lock: u8::from(ScopeLock::Editable),
        reserved: [0; 2],
        creator: owner,
        index: PodU16::new(0),
        authority: owner,
        maximum_age: defaults.header.maximum_age,
        guard_program: Default::default(),
        guard_config: Default::default(),
        entries: defaults.header.entries,
    };
    let seeds = [SCOPE_SEED, ctx.accounts.owner.address().as_ref(), &[ctx.bumps.scope]];
    let size = scope_len(defaults.entries.len())?;
    anchor_lang::create_account_signed(ctx.accounts.payer.account(), &view, size, &crate::ID, &seeds)?;

    write_scope(&mut view, &header, defaults.entries)
}
