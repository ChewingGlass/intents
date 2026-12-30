//! The registry schedules a step's stated action in a guard's counter. Only `execute` signs as the
//! guard's executor, for the stated action of a step of `guard.schedule`
//! (`crate::verify::guard_calls`). The guard checks the wallet's signature too.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;
use intents_spec::registry::guard_hook::{EXECUTOR_SEED, GUARD_SCHEDULE};
use intents_spec::AccountRole;

use crate::verify::guard_calls::{action_data, GuardExecutor};

/// The guard checks the wallet, the scope and the counter. The registry checks only the executor.
#[derive(Accounts)]
pub struct GuardSchedule {
    pub guard: AddressOnly,
    #[account(seeds = [EXECUTOR_SEED, guard.address().as_ref()], bump)]
    pub executor: Signer,
    pub wallet: Signer,
    pub scope: AddressOnly,
    #[account(mut)]
    pub counter: AddressOnly,
    #[account(mut)]
    pub rent_payer: Signer,
    pub system_program: Program<System>,
}

pub fn guard_schedule(ctx: &mut Context<GuardSchedule>, action: Vec<u8>) -> Result<()> {
    let accounts = &ctx.accounts;
    let executor = GuardExecutor { guard: accounts.guard.account(), executor: accounts.executor.account() };
    let roles = [
        (accounts.wallet.account(), AccountRole::ReadonlySigner),
        (accounts.scope.account(), AccountRole::Readonly),
        (accounts.counter.account(), AccountRole::Writable),
        (accounts.rent_payer.account(), AccountRole::WritableSigner),
        (accounts.system_program.account(), AccountRole::Readonly),
    ];

    executor.call(&roles, &action_data(&GUARD_SCHEDULE, &action)?)
}
