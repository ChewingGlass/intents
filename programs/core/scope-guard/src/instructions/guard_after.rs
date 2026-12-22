use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_spec::registry::guard_hook::{AfterClaim, EXECUTOR_SEED};

use crate::breaker;
use crate::clock::now;
use crate::holdings::Losses;
use crate::hook::ClaimedAccounts;
use crate::state::{CounterV1, REGISTRY};

/// The registry's hook after the steps of an `execute` call. It charges the principal's losses in
/// the call and the relay fee to the spending limits of the config that `GuardBefore` copied. The
/// tracked accounts and the tail follow these accounts.
#[derive(Accounts)]
pub struct GuardAfter {
    #[account(seeds = [EXECUTOR_SEED, crate::ID.as_ref()], bump, seeds::program = REGISTRY)]
    pub executor: Signer,
    #[account(address = counter.scope_address() @ ProgramError::InvalidArgument)]
    pub scope: AddressOnly,
    pub config: AddressOnly,
    #[account(
        mut,
        constraint = counter.is_valid() @ ProgramError::InvalidAccountData,
        constraint = counter.active == 1 @ ProgramError::UninitializedAccount
    )]
    pub counter: Account<CounterV1>,
    #[account(address = counter.wallet_address() @ ProgramError::InvalidArgument)]
    // allow-account-check: a wallet that any program can own, whose value the hook measures
    pub principal: UncheckedAccount,
}

pub(crate) fn guard_after(accounts: &mut GuardAfter, remaining: &[AccountView], claim: &AfterClaim) -> Result<()> {
    let counter_view = *accounts.counter.account();
    let named =
        ClaimedAccounts { scope: accounts.scope.account(), counter: &counter_view, principal: &accounts.principal };
    let tracked = named.tracked(claim.head(), remaining)?;
    let counter = &mut *accounts.counter;
    require!(
        counter.slot.get() == Clock::get()?.slot
            && counter.tracked_hash == claim.head().tracked_hash
            && counter.step_count == claim.head().step_count,
        ProgramError::InvalidAccountData
    );

    let mut losses = Losses::new(claim.head().relay_fee.get());
    for (before, view) in counter.holdings.iter().zip(named.holders(tracked)) {
        losses.track(before, &named.holding(view)?)?;
    }

    breaker::charge(&counter.config, &mut counter.debts, &losses, now()?)?;
    counter.active = 0;

    Ok(())
}
