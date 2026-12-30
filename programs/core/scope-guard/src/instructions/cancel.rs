use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_spec::registry::guard::schedule::remove;

use super::schedule::stated_action;
use crate::error::GuardError;
use crate::state::{
    counter_identity, counter_tail, release_spare, shrink_keeping_rent, Counter, RegistryScope, EXECUTOR,
};

/// The scope authority or the wallet cancels a scheduled action. Only the registry's `guard_cancel`
/// and `guard_cancel_by_version` sign as the executor, and the registry renders what each removes in
/// the text of the cancel. The counter's spare rent, the cancelled entry's included, goes to the
/// wallet.
#[derive(Accounts)]
pub struct Cancel {
    #[account(address = EXECUTOR)]
    pub executor: Signer,
    #[account(
        constraint = [scope.authority(), counter_identity(&counter)?.wallet].contains(authority.address())
            @ GuardError::NotCanceller
    )]
    pub authority: Signer,
    #[account(address = counter_identity(&counter)?.scope @ GuardError::WrongScope)]
    pub scope: RegistryScope,
    #[account(mut, address = counter_identity(&counter)?.wallet @ GuardError::WrongWallet)]
    pub wallet: AddressOnly,
    #[account(mut)]
    pub counter: Counter,
}

pub fn cancel(ctx: &mut Context<Cancel>, action: Vec<u8>) -> Result<()> {
    let stated = stated_action(&action)?;
    let schedules = counter_tail(&mut ctx.accounts.counter)?.schedules;
    let removed = remove(schedules, &stated).map_err(|_| GuardError::WrongVersion)?;
    let removed = removed.ok_or(GuardError::NotScheduled)?;

    ctx.accounts.free(removed.len)
}

impl Cancel {
    /// Takes the `freed` bytes off the counter and returns the spare rent to the wallet.
    pub fn free(&mut self, freed: usize) -> Result<()> {
        shrink_keeping_rent(&mut self.counter, freed)?;

        release_spare(&self.counter, self.wallet.account())
    }
}
