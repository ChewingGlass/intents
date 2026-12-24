use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_spec::registry::guard_hook::{BeforeClaim, EXECUTOR_SEED};
use intents_spec::wire::{Checked, PodU64};

use crate::breaker;
use crate::clock::now;
use crate::code::CallPhase;
use crate::error::GuardError;
use crate::hook::{ClaimedAccounts, MeasuredWallet};
use crate::state::{Config, Counter, REGISTRY};

/// The registry's hook before the steps of an `execute` call. It records the holdings of the
/// principal, and checks and records the delay and cooldown of each step. The tracked accounts and
/// the tail follow these accounts.
#[derive(Accounts)]
pub struct GuardBefore {
    #[account(seeds = [EXECUTOR_SEED, crate::ID.as_ref()], bump, seeds::program = REGISTRY)]
    pub executor: Signer,
    #[account(address = config.scope_address() @ GuardError::WrongScope)]
    pub scope: AddressOnly,
    pub config: Config,
    #[account(
        mut,
        constraint = counter.scope_address() == *scope.address() @ GuardError::WrongScope,
        constraint = counter.phase() == Ok(CallPhase::Idle) @ GuardError::CallOpen
    )]
    pub counter: Counter,
    #[account(address = counter.wallet_address() @ GuardError::WrongWallet)]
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

    let now = now()?;
    let counter = &mut **accounts.counter;
    counter.config = **accounts.config;
    for step in claim.steps() {
        breaker::check_timing(&counter.config, counter, step, now)?;
        breaker::complete(counter, step, now)?;
    }

    for (holding, view) in counter.holdings.iter_mut().zip(named.holders(tracked)) {
        *holding = named.holding(view)?;
    }

    counter.step_count = claim.head().step_count;
    counter.tracked_hash = claim.head().tracked_hash;
    counter.slot = PodU64::new(Clock::get()?.slot);
    counter.phase = Checked::new(CallPhase::InCall);

    Ok(())
}
