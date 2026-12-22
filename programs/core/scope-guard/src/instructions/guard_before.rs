use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_spec::registry::guard_hook::{BeforeClaim, EXECUTOR_SEED};
use intents_spec::wire::PodU64;

use crate::breaker;
use crate::clock::now;
use crate::hook::ClaimedAccounts;
use crate::state::{ConfigV1, CounterV1, REGISTRY};

/// The registry's hook before the steps of an `execute` call. It records the holdings of the
/// principal, and checks and records the delay and cooldown of each step. The tracked accounts and
/// the tail follow these accounts.
#[derive(Accounts)]
pub struct GuardBefore {
    #[account(seeds = [EXECUTOR_SEED, crate::ID.as_ref()], bump, seeds::program = REGISTRY)]
    pub executor: Signer,
    #[account(address = config.scope_address() @ ProgramError::InvalidArgument)]
    pub scope: AddressOnly,
    #[account(constraint = config.is_valid() @ ProgramError::InvalidAccountData)]
    pub config: Account<ConfigV1>,
    #[account(
        mut,
        constraint = counter.is_valid() @ ProgramError::InvalidAccountData,
        constraint = counter.scope_address() == *scope.address() @ ProgramError::InvalidArgument,
        constraint = counter.active == 0 @ ProgramError::AccountAlreadyInitialized
    )]
    pub counter: Account<CounterV1>,
    #[account(address = counter.wallet_address() @ ProgramError::InvalidArgument)]
    // allow-account-check: a wallet that any program can own, whose value the hook measures
    pub principal: UncheckedAccount,
}

/// The after claim lists no steps, so this hook stamps each step's schedule and cooldown. A call
/// that fails after it reverts the stamps with the rest of the transaction.
pub(crate) fn guard_before(accounts: &mut GuardBefore, remaining: &[AccountView], claim: &BeforeClaim) -> Result<()> {
    let counter_view = *accounts.counter.account();
    let named =
        ClaimedAccounts { scope: accounts.scope.account(), counter: &counter_view, principal: &accounts.principal };
    let tracked = named.tracked(claim.head(), remaining)?;

    let now = now()?;
    let counter = &mut *accounts.counter;
    counter.config = *accounts.config;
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
    counter.active = 1;

    Ok(())
}
