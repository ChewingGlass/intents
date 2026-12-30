//! The scope names a guard with its config, as `ScopeUpdate::AddGuard` adds it, unless the scope
//! names that guard already. One step can then set a guard rule and turn the guard on, whatever the
//! scope held before. A scope that names the guard with the same config changes in no byte and
//! records no pending change, so every lock allows it.

use anchor_lang::prelude::*;
use intents_builder::account::{is_uninitialized, AddressOnly};

use crate::error::RegistryError;
use crate::instructions::update_scope::{ScopeGuardArgs, ScopeUpdate};
use crate::state::scope::ScopeAccount;
use crate::state::spec_address;

/// The config must be an account that the guard program owns, because a guard without its config
/// refuses every text of the scope, also the text that removes the guard.
#[derive(Accounts)]
#[instruction(_guard: ScopeGuardArgs)]
pub struct EnsureScopeGuard {
    #[account(mut)]
    pub scope: ScopeAccount,
    #[account(address = scope.authority() @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    #[account(
        address = _guard.config @ RegistryError::GuardConfigMissing,
        owner = _guard.program @ RegistryError::GuardConfigMissing,
        constraint = !is_uninitialized(config.account()) @ RegistryError::GuardConfigMissing,
        constraint = _guard.program != crate::ID @ RegistryError::InvalidScope
    )]
    pub config: AddressOnly,
}

/// An added guard tightens the scope, so it applies at once under every lock that allows it. This
/// instruction holds no pending account, so a change that would wait for the loosening delay refuses.
pub fn scope_ensure_guard(ctx: &mut Context<EnsureScopeGuard>, guard: ScopeGuardArgs) -> Result<()> {
    let scope = &mut ctx.accounts.scope;
    let guards = scope.guards().map_err(|_| RegistryError::InvalidScope)?;
    if let Some(named) = guards.iter().find(|target| target.program == spec_address(&guard.program)) {
        require!(named.config == spec_address(&guard.config), RegistryError::GuardConfigDiffers);

        return Ok(());
    }

    let revision = ScopeUpdate::AddGuard(guard).revise(scope, &[])?;
    let waits = revision.effect.waits_under(scope.current_lock()?)?;
    require!(!waits, RegistryError::ScopeLocked);

    **scope = revision.header.into();

    Ok(())
}
