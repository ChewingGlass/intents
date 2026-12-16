use anchor_lang::prelude::*;
use intents_spec::scope::{GuardTarget, ScopeLock, GUARD_CONFIG_SEED};
use intents_spec::Address as SpecAddress;

use crate::state::{address, ConfigV1, RegistryScope};

/// The scope authority creates or replaces the guard's config of the scope.
#[derive(Accounts)]
pub struct Configure {
    #[account(mut, address = scope.authority()? @ ProgramError::MissingRequiredSignature)]
    pub authority: Signer,
    pub scope: RegistryScope,
    #[account(init_if_needed, payer = authority, seeds = [GUARD_CONFIG_SEED, scope.address().as_ref()], bump)]
    pub config: Account<ConfigV1>,
    pub system_program: Program<System>,
}

impl Configure {
    fn require_scope(&self, next: &ConfigV1) -> Result<()> {
        require!(next.scope == address(&self.scope), ProgramError::InvalidArgument);

        Ok(())
    }
}

/// A frozen scope keeps its config. A `narrowOnly` scope only narrows the config that it has.
#[access_control(next.validate(), ctx.accounts.require_scope(next))]
pub fn configure(ctx: &mut Context<Configure>, next: &ConfigV1) -> Result<()> {
    let header = ctx.accounts.scope.header()?;
    let lock = header.lock().map_err(|_| ProgramError::InvalidAccountData)?;
    require!(lock != ScopeLock::Frozen, ProgramError::Immutable);

    // `init_if_needed` leaves a new config zeroed, and a stored config always has a version.
    let config = &mut ctx.accounts.config;
    if config.version == 0 {
        let guard = header.guard().map_err(|_| ProgramError::InvalidAccountData)?;
        require!(may_create_config(lock, guard, &address(config.account())), ProgramError::Immutable);
    } else {
        require!(lock == ScopeLock::Editable || next.no_wider_than(config)?, ProgramError::Immutable);
    }

    **config = *next;

    Ok(())
}

/// A scope that names this config as its guard refuses every span while the config is missing. Under
/// `narrowOnly`, creating the config then widens the scope, so only a scope that names no such guard
/// yet can have it created. The authority creates the config before `scope.setGuard`.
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
        Some(GuardTarget { program: SpecAddress(crate::ID.to_bytes()), config })
    }

    #[test]
    fn a_narrow_only_scope_creates_the_config_only_before_it_names_the_guard() {
        assert!(may_create_config(ScopeLock::NarrowOnly, None, &CONFIG));
        assert!(may_create_config(ScopeLock::NarrowOnly, guard(SpecAddress([6; 32])), &CONFIG));
        assert!(!may_create_config(ScopeLock::NarrowOnly, guard(CONFIG), &CONFIG));
    }

    #[test]
    fn an_editable_scope_creates_the_config_and_a_frozen_scope_does_not() {
        assert!(may_create_config(ScopeLock::Editable, guard(CONFIG), &CONFIG));
        assert!(!may_create_config(ScopeLock::Frozen, None, &CONFIG));
    }
}
