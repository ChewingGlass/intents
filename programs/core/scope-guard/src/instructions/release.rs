use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;

use crate::error::GuardError;
use crate::state::{counter_identity, release_spare, Counter};

/// Anyone returns a counter's spare rent to its wallet. A run of a scheduled action frees its
/// entry's bytes inside a hook, which cannot write the wallet, so the rent stays in the counter.
#[derive(Accounts)]
pub struct Release {
    #[account(mut)]
    pub counter: Counter,
    #[account(mut, address = counter_identity(&counter)?.wallet @ GuardError::WrongWallet)]
    pub wallet: AddressOnly,
}

pub fn release(ctx: &mut Context<Release>) -> Result<()> {
    release_spare(&ctx.accounts.counter, ctx.accounts.wallet.account())
}
