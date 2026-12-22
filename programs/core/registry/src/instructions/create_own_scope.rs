use anchor_lang::prelude::*;
use intents_spec::registry::scope::{
    Enforcement, ScopeGuardsV2, ScopeHeader, ScopeLock, SCOPE_DEFAULTS_SEED, SCOPE_SEED, SCOPE_VERSION,
};
use intents_spec::wire::{Checked, PodU16, Reserved};

use crate::state::scope::{set_entries, space, ScopeAccount, ScopeDefaultsAccount};
use crate::state::spec_header::SpecHeader;
use crate::state::{absent, load_or_create, spec_address};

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
    let view = ctx.accounts.scope.account();
    if !absent(view) {
        return ScopeAccount::load(*view).map(drop);
    }

    let defaults = &ctx.accounts.defaults;
    let owner = spec_address(ctx.accounts.owner.address());
    let seeds = [SCOPE_SEED, ctx.accounts.owner.address().as_ref(), &[ctx.bumps.scope]];
    let mut scope: ScopeAccount =
        load_or_create(view, &ctx.accounts.payer, space::<SpecHeader<ScopeHeader>>(defaults.len())?, &seeds)?;

    *scope = ScopeHeader {
        version: SCOPE_VERSION,
        lock: Checked::new(ScopeLock::Editable),
        loosen_delay_hours: PodU16::new(0),
        creator: owner,
        index: PodU16::new(0),
        authority: owner,
        maximum_age: defaults.maximum_age,
        enforcement: Checked::new(Enforcement::Unenforced),
        reserved: Reserved::ZERO,
        follows: Default::default(),
        guards: ScopeGuardsV2::NONE,
    }
    .into();

    set_entries(&mut scope, &mut defaults.as_slice().to_vec(), &ctx.accounts.payer)
}
