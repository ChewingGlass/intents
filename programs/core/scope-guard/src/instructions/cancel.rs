use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_spec::registry::guard::schedule::remove;

use super::schedule::stated_action;
use crate::error::GuardError;
use crate::state::{counter_identity, counter_tail, release_spare, shrink_keeping_rent, Counter, RegistryScope};

/// The scope authority or the wallet cancels a scheduled action. The registry renders the action in
/// the text of the cancel. The counter's spare rent, the cancelled entry's included, goes to the wallet.
#[derive(Accounts)]
pub struct Cancel {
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

    shrink_keeping_rent(&mut ctx.accounts.counter, removed.len)?;

    release_spare(&ctx.accounts.counter, ctx.accounts.wallet.account())
}
