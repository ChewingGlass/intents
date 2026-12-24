use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_spec::registry::guard_hook::{AfterClaim, EXECUTOR_SEED};
use intents_spec::wire::Checked;

use crate::breaker;
use crate::clock::now;
use crate::code::CallPhase;
use crate::error::GuardError;
use crate::holdings::Losses;
use crate::hook::{ClaimedAccounts, MeasuredWallet};
use crate::state::{Counter, REGISTRY};

/// The registry's hook after the steps of an `execute` call. It charges the principal's losses in
/// the call and the relay fee to the spending limits of the config that `GuardBefore` copied. The
/// tracked accounts and the tail follow these accounts.
#[derive(Accounts)]
pub struct GuardAfter {
    #[account(seeds = [EXECUTOR_SEED, crate::ID.as_ref()], bump, seeds::program = REGISTRY)]
    pub executor: Signer,
    #[account(address = counter.scope_address() @ GuardError::WrongScope)]
    pub scope: AddressOnly,
    pub config: AddressOnly,
    #[account(mut, constraint = counter.phase() == Ok(CallPhase::InCall) @ GuardError::NoCallOpen)]
    pub counter: Counter,
    #[account(address = counter.wallet_address() @ GuardError::WrongWallet)]
    pub principal: MeasuredWallet,
}

pub(crate) fn guard_after(ctx: &mut Context<GuardAfter>, claim: &AfterClaim) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let accounts = &mut ctx.accounts;
    let counter_view = *accounts.counter.account();
    let named =
        ClaimedAccounts { scope: accounts.scope.account(), counter: &counter_view, principal: &accounts.principal };
    let tracked = named.tracked(claim.head(), remaining)?;
    let counter = &mut **accounts.counter;
    require!(
        counter.slot.get() == Clock::get()?.slot
            && counter.tracked_hash == claim.head().tracked_hash
            && counter.step_count == claim.head().step_count,
        GuardError::CallDiffers
    );

    let mut losses = Losses::new(claim.head().relay_fee.get());
    for (before, view) in counter.holdings.iter().zip(named.holders(tracked)) {
        losses.track(before, &named.holding(view)?)?;
    }

    breaker::charge(&counter.config, &mut counter.debts, &losses, now()?)?;
    counter.phase = Checked::new(CallPhase::Idle);

    Ok(())
}
