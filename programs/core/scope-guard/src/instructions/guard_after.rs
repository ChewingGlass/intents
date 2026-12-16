use anchor_lang::prelude::*;
use intents_spec::REGISTRY_PROGRAM;

use crate::breaker;
use crate::clock::now;
use crate::holdings::Losses;
use crate::hook::ReceiptAccounts;
use crate::state::{address, CounterV1};

const REGISTRY: Address = Address::new_from_array(REGISTRY_PROGRAM.0);

/// The registry's hook after a guarded span. It charges the wallet's losses in the span to the
/// spending limits of the config that `GuardBefore` copied. The tracked accounts follow these
/// accounts. The receipt binds the config, so the hook does not read it.
#[derive(Accounts)]
pub struct GuardAfter {
    #[account(owner = REGISTRY @ ProgramError::InvalidAccountOwner)]
    pub scratch: UncheckedAccount,
    #[account(address = counter.scope_address() @ ProgramError::InvalidArgument)]
    pub scope: UncheckedAccount,
    pub config: UncheckedAccount,
    #[account(
        mut,
        constraint = counter.is_valid() @ ProgramError::InvalidAccountData,
        constraint = counter.active == 1 && counter.scratch == address(&scratch) @ ProgramError::UninitializedAccount
    )]
    pub counter: Account<CounterV1>,
    #[account(address = counter.wallet_address() @ ProgramError::InvalidArgument)]
    pub wallet: UncheckedAccount,
}

pub(crate) fn guard_after(accounts: &mut GuardAfter, tracked: &[AccountView]) -> Result<()> {
    let named = ReceiptAccounts {
        scope: *accounts.scope,
        config: *accounts.config,
        counter: *accounts.counter.account(),
        wallet: *accounts.wallet,
    };
    let scratch = accounts.scratch.try_borrow()?;
    let receipt = named.receipt(&scratch, tracked)?;
    let counter = &mut *accounts.counter;
    require!(
        counter.slot.get() == Clock::get()?.slot && counter.count == receipt.accounts_count,
        ProgramError::InvalidAccountData
    );

    let mut losses = Losses::new(receipt.claim.declared_outflow.get());
    let views = core::iter::once(&named.wallet).chain(tracked);
    for (before, view) in counter.holdings.iter().zip(views) {
        losses.track(before, &named.holding(view, receipt)?)?;
    }

    let now = now()?;
    breaker::charge(&counter.config, &mut counter.debts, &losses, now)?;
    breaker::complete(counter, &receipt.claim, now)?;
    counter.active = 0;

    Ok(())
}
