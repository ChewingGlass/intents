use anchor_lang::prelude::*;
use intents_accounts::account::AddressOnly;
use intents_spec::registry::scope::GUARD_COUNTER_SEED;

use crate::error::GuardError;
use crate::state::{address, Config, Counter, RegistryScope, VERSION};

/// Anyone creates the counter of a wallet under a scope that has a config.
#[derive(Accounts)]
pub struct Register {
    #[account(mut)]
    pub payer: Signer,
    pub scope: RegistryScope,
    #[account(constraint = config.scope_address() == *scope.address() @ GuardError::WrongScope)]
    pub config: Config,
    pub wallet: AddressOnly,
    #[account(
        init,
        payer = payer,
        seeds = [GUARD_COUNTER_SEED, scope.address().as_ref(), wallet.address().as_ref()],
        bump
    )]
    pub counter: Counter,
    pub system_program: Program<System>,
}

pub fn register(ctx: &mut Context<Register>) -> Result<()> {
    let scope = address(ctx.accounts.scope.account());
    let wallet = address(ctx.accounts.wallet.account());
    let counter = &mut ctx.accounts.counter;
    counter.version = VERSION;
    counter.scope = scope;
    counter.wallet = wallet;

    Ok(())
}
