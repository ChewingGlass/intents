use alloc::vec;

use anchor_lang::prelude::*;
use intents_accounts::stored::{create_with_tail, resize_tail, MaybeCreated};
use intents_spec::registry::guard::{
    added_timing_problem, rules_problem, GuardConfig, GuardConfigDoc, RulesProblem, GUARD_CONFIG_VERSION,
};
use intents_spec::registry::scope::{GuardTarget, ScopeLock, GUARD_CONFIG_SEED};
use intents_spec::wire::{Builder, Checked, PodU64};
use intents_spec::Address as SpecAddress;

use super::rules::RuleSet;
use crate::clock::Now;
use crate::error::GuardError;
use crate::state::{address, config_rules, Config, ConfigV1, RegistryScope};

/// The scope authority creates or changes the guard's config of the scope: the whole rule set, or
/// one rule at a time against the stored rules. Each change goes through [`write_rules`].
#[derive(Accounts)]
pub struct Configure {
    #[account(mut, address = scope.authority() @ GuardError::NotScopeAuthority)]
    pub authority: Signer,
    pub scope: RegistryScope,
    #[account(mut, seeds = [GUARD_CONFIG_SEED, scope.address().as_ref()], bump)]
    pub config: MaybeCreated<Config>,
    pub system_program: Program<System>,
}

impl Configure {
    /// The stored rules, or the rules of a config that limits nothing when there is none yet.
    pub fn stored_rules(&self) -> Result<RuleSet> {
        match self.config.existing() {
            Some(config) => RuleSet::stored(&config_rules(config)?),
            None => Ok(RuleSet::none()),
        }
    }
}

/// Writes `next`, and starts each raised delay at the clock's time. A frozen scope keeps its config.
/// A `narrowOnly` scope only narrows the config that it has, and an editable scope with a loosening
/// delay only narrows the config that its guard names. A wider config then waits in the registry: the
/// authority removes the guard, changes the config, and adds the guard again.
pub fn write_rules(ctx: &mut Context<Configure>, next: RuleSet) -> Result<()> {
    let Configure { authority, scope, config, .. } = &mut ctx.accounts;
    let guards = scope.guards().map_err(|_| GuardError::BadScope)?;
    let guard = guards.iter().find(|target| target.program == SpecAddress(crate::ID.to_bytes())).copied();
    let config_key = address(config.account());
    let in_force = guard.is_some_and(|target| target.config == config_key);
    let lock =
        effective_lock(scope.lock().map_err(|_| GuardError::BadScope)?, scope.loosen_delay_hours.get(), in_force);
    require!(lock != ScopeLock::Frozen, GuardError::ScopeLocked);

    let stored = config.existing().map(config_rules).transpose()?;
    let stored_timings = stored.as_ref().map(GuardConfig::timings).transpose().map_err(|_| GuardError::BadConfig)?;
    let stored_timings = stored_timings.unwrap_or_default();
    let next = next.stamped(stored_timings, Now::read()?.unix_seconds);
    let problem = rules_problem(next.unlisted, &next.mints, &next.timings)
        .or_else(|| added_timing_problem(&next.timings, stored_timings));
    if let Some(problem) = problem {
        return Err(refusal(problem).into());
    }

    let generation = stored.as_ref().map_or(0, GuardConfig::generation).checked_add(1);
    let bytes = config_bytes(address(scope.account()), generation.ok_or(ProgramError::ArithmeticOverflow)?, &next)?;
    let written = GuardConfig::parse(&bytes).map_err(|_| GuardError::BadConfig)?;
    let allowed = match &stored {
        Some(stored) => {
            lock == ScopeLock::Editable || written.no_wider_than(stored).map_err(|_| GuardError::BadConfig)?
        }
        None => may_create_config(lock, guard, &config_key),
    };
    require!(allowed, GuardError::ScopeLocked);

    match config {
        MaybeCreated::Existing(existing) => {
            resize_tail(existing, bytes.len(), authority)?;
            existing.as_mut_slice().copy_from_slice(&bytes);
        }
        MaybeCreated::Missing(view) => {
            let scope_key = scope.address().to_bytes();
            let seeds: [&[u8]; 3] = [GUARD_CONFIG_SEED, &scope_key, &[ctx.bumps.config]];
            let header = ConfigV1 { reserved: [0; 8] };
            let mut created = create_with_tail(view, authority, header, bytes.len(), &seeds, &crate::ID)?;
            created.as_mut_slice().copy_from_slice(&bytes);
        }
    }

    Ok(())
}

fn refusal(problem: RulesProblem) -> GuardError {
    match problem {
        RulesProblem::Malformed => GuardError::BadConfig,
        RulesProblem::NoSolCap => GuardError::NoSolCap,
        RulesProblem::SolCapTooLow => GuardError::SolCapTooLow,
        RulesProblem::WrappedSolCap => GuardError::WrappedSolCap,
        RulesProblem::TimingTooLong => GuardError::TimingTooLong,
        RulesProblem::DelayedSchedule => GuardError::DelayedSchedule,
        RulesProblem::TimedGuardRemoval => GuardError::TimedGuardRemoval,
        RulesProblem::TimedDefence => GuardError::TimedDefence,
    }
}

fn config_bytes(scope: SpecAddress, generation: u64, rules: &RuleSet) -> Result<alloc::vec::Vec<u8>> {
    let builder = Builder::<GuardConfigDoc> {
        version: GUARD_CONFIG_VERSION,
        unlisted: Checked::new(rules.unlisted),
        scope,
        generation: PodU64::new(generation),
        mints: &rules.mints,
        timings: &rules.timings,
        pool: &[],
    };
    let mut bytes = vec![0; builder.head_len()];
    builder.write_head(&mut bytes).map_err(|_| GuardError::BadConfig)?;

    Ok(bytes)
}

/// An editable scope with a loosening delay only narrows the config that its guard names.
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
