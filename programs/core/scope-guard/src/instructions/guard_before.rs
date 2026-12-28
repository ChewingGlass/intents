use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_spec::registry::guard::CallPhase;
use intents_spec::registry::guard_hook::BeforeClaim;
use intents_spec::wire::{Checked, PodU64};

use crate::breaker;
use crate::clock::Now;
use crate::error::GuardError;
use crate::hook::{ClaimedAccounts, MeasuredWallet};
use crate::state::{config_rules, config_scope, counter_identity, counter_state_mut, Config, Counter, EXECUTOR};

/// The registry's hook before the steps of an `execute` call. It records the holdings of the
/// principal, and checks and records the delay and cooldown of each step. The tracked accounts and
/// the tail follow these accounts.
#[derive(Accounts)]
pub struct GuardBefore {
    #[account(address = EXECUTOR)]
    pub executor: Signer,
    #[account(address = config_scope(&config)? @ GuardError::WrongScope)]
    pub scope: AddressOnly,
    pub config: Config,
    #[account(
        mut,
        constraint = counter_identity(&counter)?.scope == *scope.address() @ GuardError::WrongScope,
        constraint = counter_identity(&counter)?.phase == Ok(CallPhase::Idle) @ GuardError::CallOpen
    )]
    pub counter: Counter,
    #[account(address = counter_identity(&counter)?.wallet @ GuardError::WrongWallet)]
    pub principal: MeasuredWallet,
}

/// The after claim lists no steps, so this hook stamps each step's schedule and cooldown. A call
/// that fails after it reverts the stamps with the rest of the transaction.
pub(crate) fn guard_before(ctx: &mut Context<GuardBefore>, claim: &BeforeClaim) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let accounts = &mut ctx.accounts;
    let counter_view = *accounts.counter.account();
    let named =
        ClaimedAccounts { scope: accounts.scope.account(), counter: &counter_view, principal: &accounts.principal };
    let tracked = named.tracked(claim.head(), remaining)?;

    let now = Now::read()?;
    let config = config_rules(&accounts.config)?;
    let mut state = counter_state_mut(&mut accounts.counter)?;
    let parts = state.parts().map_err(|_| GuardError::WrongVersion)?;
    for step in claim.steps() {
        breaker::check_timing(&config, parts.cooldowns, parts.scheduled, step, now.unix_seconds)?;
        breaker::complete(&config, parts.cooldowns, parts.scheduled, step, now.unix_seconds)?;
    }

    for (holding, view) in parts.holdings.iter_mut().zip(named.holders(tracked)) {
        *holding = named.holding(view)?;
    }

    let fixed = parts.fixed;
    fixed.generation = PodU64::new(config.generation());
    fixed.step_count = claim.head().step_count;
    fixed.tracked_hash = claim.head().tracked_hash;
    fixed.slot = PodU64::new(now.slot);
    fixed.phase = Checked::new(CallPhase::InCall);

    Ok(())
}
