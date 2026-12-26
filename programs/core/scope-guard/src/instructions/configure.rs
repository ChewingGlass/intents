use anchor_lang::prelude::*;
use intents_spec::registry::scope::{GuardTarget, ScopeLock, GUARD_CONFIG_SEED};
use intents_spec::Address as SpecAddress;

use crate::error::GuardError;
use crate::state::{address, Config, ConfigV1, RegistryScope};

/// The scope authority creates or replaces the guard's config of the scope.
#[derive(Accounts)]
pub struct Configure {
    #[account(mut, address = scope.authority() @ GuardError::NotScopeAuthority)]
    pub authority: Signer,
    pub scope: RegistryScope,
    #[account(init_if_needed, payer = authority, seeds = [GUARD_CONFIG_SEED, scope.address().as_ref()], bump)]
    pub config: Config,
    pub system_program: Program<System>,
}

impl Configure {
    fn require_scope(&self, next: &ConfigV1) -> Result<()> {
        require!(next.scope == address(self.scope.account()), GuardError::WrongScope);

        Ok(())
    }
}

/// A frozen scope keeps its config. A `narrowOnly` scope only narrows the config that it has.
#[access_control(next.validate(), ctx.accounts.require_scope(next))]
pub fn configure(ctx: &mut Context<Configure>, next: &ConfigV1) -> Result<()> {
    let header = &ctx.accounts.scope;
    let guards = header.guards().map_err(|_| GuardError::BadScope)?;
    let guard = guards.iter().find(|target| target.program == SpecAddress(crate::ID.to_bytes())).copied();
    let config = &mut ctx.accounts.config;
    let in_force = guard.is_some_and(|target| target.config == address(config.account()));
    let lock =
        effective_lock(header.lock().map_err(|_| GuardError::BadScope)?, header.loosen_delay_hours.get(), in_force);
    require!(lock != ScopeLock::Frozen, GuardError::ScopeLocked);

    // `init_if_needed` leaves a new config zeroed, and a stored config always has a version.
    if config.version == 0 {
        require!(may_create_config(lock, guard, &address(config.account())), GuardError::ScopeLocked);
    } else {
        require!(lock == ScopeLock::Editable || next.no_wider_than(config)?, GuardError::ScopeLocked);
    }

    ***config = *next;

    Ok(())
}

/// An editable scope with a loosening delay only narrows the config that its guard names. A wider
/// config waits for the delay in the registry: the authority removes the guard, changes the config,
/// and adds the guard again, which is a tightening.
fn effective_lock(lock: ScopeLock, loosen_delay_hours: u16, in_force: bool) -> ScopeLock {
    match (lock, loosen_delay_hours > 0 && in_force) {
        (ScopeLock::Editable, true) => ScopeLock::NarrowOnly,
        (lock, _) => lock,
    }
}

/// A scope that names this config as its guard refuses every span while the config is missing. Under
/// `narrowOnly`, creating the config then widens the scope, so only a scope that names no such guard
/// yet can have it created. The authority creates the config before `scope.addGuard`.
fn may_create_config(lock: ScopeLock, guard: Option<GuardTarget>, config: &SpecAddress) -> bool {
    match lock {
        ScopeLock::Editable => true,
        ScopeLock::NarrowOnly => !guard.is_some_and(|target| target.config == *config),
        ScopeLock::Frozen => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: SpecAddress = SpecAddress([5; 32]);

    fn guard(config: SpecAddress) -> Option<GuardTarget> {
        let executor = SpecAddress(crate::state::EXECUTOR.to_bytes());
        let reserved = intents_spec::wire::Reserved::ZERO;

        Some(GuardTarget { program: SpecAddress(crate::ID.to_bytes()), config, executor, executor_bump: 254, reserved })
    }

    #[test]
    fn a_narrow_only_scope_creates_the_config_only_before_it_names_the_guard() {
        assert!(may_create_config(ScopeLock::NarrowOnly, None, &CONFIG));
        assert!(may_create_config(ScopeLock::NarrowOnly, guard(SpecAddress([6; 32])), &CONFIG));
        assert!(!may_create_config(ScopeLock::NarrowOnly, guard(CONFIG), &CONFIG));
    }

    #[test]
    fn a_loosening_delay_narrows_only_the_config_in_force() {
        assert_eq!(effective_lock(ScopeLock::Editable, 24, true), ScopeLock::NarrowOnly);
        assert_eq!(effective_lock(ScopeLock::Editable, 24, false), ScopeLock::Editable);
        assert_eq!(effective_lock(ScopeLock::Editable, 0, true), ScopeLock::Editable);
        assert_eq!(effective_lock(ScopeLock::Frozen, 24, true), ScopeLock::Frozen);
    }

    #[test]
    fn an_editable_scope_creates_the_config_and_a_frozen_scope_does_not() {
        assert!(may_create_config(ScopeLock::Editable, guard(CONFIG), &CONFIG));
        assert!(!may_create_config(ScopeLock::Frozen, None, &CONFIG));
    }
}
