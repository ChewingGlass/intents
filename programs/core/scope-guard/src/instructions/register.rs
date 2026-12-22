use anchor_lang::prelude::*;
use intents_spec::registry::scope::GUARD_COUNTER_SEED;

use crate::state::{address, ConfigV1, CounterV1, RegistryScope, VERSION};

/// Anyone creates the counter of a wallet under a scope that has a config.
#[derive(Accounts)]
pub struct Register {
    #[account(mut)]
    pub payer: Signer,
    #[account(constraint = scope.is_valid() @ ProgramError::InvalidAccountData)]
    pub scope: RegistryScope,
    #[account(
        constraint = config.is_valid() @ ProgramError::InvalidAccountData,
        constraint = config.scope_address() == *scope.address() @ ProgramError::InvalidArgument
    )]
    pub config: Account<ConfigV1>,
    pub wallet: UncheckedAccount,
    #[account(
        init,
        payer = payer,
        seeds = [GUARD_COUNTER_SEED, scope.address().as_ref(), wallet.address().as_ref()],
        bump
    )]
    pub counter: Account<CounterV1>,
    pub system_program: Program<System>,
}

pub fn register(ctx: &mut Context<Register>) -> Result<()> {
    let scope = address(ctx.accounts.scope.account());
    let wallet = address(&ctx.accounts.wallet);
    let counter = &mut ctx.accounts.counter;
    counter.version = VERSION;
    counter.scope = scope;
    counter.wallet = wallet;

    Ok(())
}
