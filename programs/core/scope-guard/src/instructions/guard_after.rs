use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_spec::registry::guard::CallPhase;
use intents_spec::registry::guard_hook::AfterClaim;
use intents_spec::wire::Checked;

use crate::breaker;
use crate::clock::Now;
use crate::error::GuardError;
use crate::holdings::Losses;
use crate::hook::{ClaimedAccounts, MeasuredWallet};
use crate::state::{config_rules, config_scope, counter_identity, counter_tail, Config, Counter, EXECUTOR};

/// The registry's hook after the steps of an `execute` call. It charges the principal's losses in
/// the call and the relay fee to the spending limits of the config as it is now. A step of the call
/// can change the config only through `write_rules`, which the lock permits as in a transaction of
/// its own, so a later config is never one that the authority could not have written before the
/// call. The tracked accounts and the tail follow these accounts.
#[derive(Accounts)]
pub struct GuardAfter {
    #[account(address = EXECUTOR)]
    pub executor: Signer,
    #[account(address = counter_identity(&counter)?.scope @ GuardError::WrongScope)]
    pub scope: AddressOnly,
    #[account(constraint = config_scope(&config)? == *scope.address() @ GuardError::WrongScope)]
    pub config: Config,
    #[account(mut, constraint = counter_identity(&counter)?.phase == Ok(CallPhase::InCall) @ GuardError::NoCallOpen)]
    pub counter: Counter,
    #[account(address = counter_identity(&counter)?.wallet @ GuardError::WrongWallet)]
    pub principal: MeasuredWallet,
}

pub(crate) fn guard_after(ctx: &mut Context<GuardAfter>, claim: &AfterClaim) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let accounts = &mut ctx.accounts;
    let counter_view = *accounts.counter.account();
    let named =
        ClaimedAccounts { scope: accounts.scope.account(), counter: &counter_view, principal: &accounts.principal };
    let tracked = named.tracked(claim.head(), remaining)?;
    let config = config_rules(&accounts.config)?;
    let mut document = counter_tail(&mut accounts.counter)?.document;
    let parts = document.parts().map_err(|_| GuardError::WrongVersion)?;
    let now = Now::read()?;
    let fixed = &*parts.fixed;
    require!(
        fixed.slot.get() == now.slot
            && fixed.tracked_hash == claim.head().tracked_hash
            && fixed.step_count == claim.head().step_count,
        GuardError::CallDiffers
    );

    let mut losses = Losses::new(claim.head().relay_fee.get(), tracked.len().saturating_add(1));
    for (before, view) in parts.holdings.iter().zip(named.holders(tracked)) {
        losses.track(before, &named.holding(view)?)?;
    }

    breaker::charge(&config, parts.debts, &losses, now.unix_seconds)?;
    parts.fixed.phase = Checked::new(CallPhase::Idle);

    Ok(())
}
