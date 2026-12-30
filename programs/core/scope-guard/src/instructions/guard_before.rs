use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_spec::registry::guard::CallPhase;
use intents_spec::registry::guard_hook::BeforeClaim;
use intents_spec::wire::{Checked, PodU64};

use crate::breaker::{self, LiveSchedules};
use crate::clock::Now;
use crate::error::GuardError;
use crate::hook::{ClaimedAccounts, MeasuredWallet};
use crate::state::{
    config_rules, config_scope, counter_identity, counter_tail, shrink_keeping_rent, Config, Counter, EXECUTOR,
};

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

/// The after claim lists no steps, so this hook takes each delayed step's schedule and stamps each
/// cooldown. A call that fails after it reverts both with the rest of the transaction.
pub(crate) fn guard_before(ctx: &mut Context<GuardBefore>, claim: &BeforeClaim) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let accounts = &mut ctx.accounts;
    let counter_view = *accounts.counter.account();
    let named =
        ClaimedAccounts { scope: accounts.scope.account(), counter: &counter_view, principal: &accounts.principal };
    let tracked = named.tracked(claim.head(), remaining)?;

    let now = Now::read()?;
    let config = config_rules(&accounts.config)?;
    let tail = counter_tail(&mut accounts.counter)?;
    let mut document = tail.document;
    let parts = document.parts().map_err(|_| GuardError::WrongVersion)?;
    let mut schedules = LiveSchedules::new(tail.schedules);
    for step in claim.steps() {
        let key = breaker::interface_key(&step.documents.interface);
        let timing = breaker::timing(&config, &key)?;
        let scheduled_at = match timing.is_some_and(|timing| timing.delay.get() > 0) {
            true => schedules.take(&step)?,
            false => None,
        };

        breaker::check_timing(timing, parts.cooldowns, &key, scheduled_at, now.unix_seconds)?;
        breaker::stamp_cooldown(&config, parts.cooldowns, &key, now.unix_seconds)?;
    }

    for (holding, view) in parts.holdings.iter_mut().zip(named.holders(tracked)) {
        *holding = named.holding(view)?;
    }

    let fixed = parts.fixed;
    fixed.step_count = claim.head().step_count;
    fixed.tracked_hash = claim.head().tracked_hash;
    fixed.slot = PodU64::new(now.slot);
    fixed.phase = Checked::new(CallPhase::InCall);

    match schedules.freed() {
        0 => Ok(()),
        freed => shrink_keeping_rent(&mut accounts.counter, freed),
    }
}
