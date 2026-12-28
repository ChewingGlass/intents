use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;
use intents_spec::registry::scope::{Enforcement, ScopeHeader, ScopeLock, SCOPE_DEFAULTS_SEED, SCOPE_SEED};

use crate::state::scope::{new_scope, set_entries, space, ScopeAccount, ScopeDefaultsAccount, ScopePlace};
use crate::state::spec_header::SpecHeader;
use crate::state::{spec_address, MaybeCreated};

/// The scope of a wallet that signs through `owner`. The caller picks no entry, lock or authority, so
/// whoever creates the scope creates the one that the owner would create.
#[derive(Accounts)]
pub struct CreateOwnScope {
    #[account(mut)]
    pub payer: Signer,
    /// It seeds the scope.
    pub owner: AddressOnly,
    #[account(seeds = [SCOPE_DEFAULTS_SEED], bump)]
    pub defaults: ScopeDefaultsAccount,
    /// Created here when it is missing. Its size follows the defaults.
    #[account(mut, seeds = [SCOPE_SEED, owner.address().as_ref()], bump)]
    pub scope: MaybeCreated<ScopeAccount>,
    pub system_program: Program<System>,
}

pub fn create_own_scope(ctx: &mut Context<CreateOwnScope>) -> Result<()> {
    let CreateOwnScope { payer, owner, defaults, scope, .. } = &mut ctx.accounts;
    if scope.existing().is_some() {
        return Ok(());
    }

    let seeds = [SCOPE_SEED, owner.address().as_ref(), &[ctx.bumps.scope]];
    let owner = spec_address(owner.address());
    let scope = scope.get_or_create(payer, space::<SpecHeader<ScopeHeader>>(defaults.len())?, &seeds, &crate::ID)?;
    let place = ScopePlace::Own(owner);

    **scope = new_scope(place, owner, ScopeLock::Editable, defaults.maximum_age, Enforcement::Unenforced).into();

    set_entries(scope, &mut defaults.as_slice().to_vec(), payer)
}
