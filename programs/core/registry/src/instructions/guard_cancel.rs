//! The registry cancels a step's stated action in a guard's counter. Only `execute` signs as the
//! guard's executor, for the stated action of a step of `guard.cancelSchedule`
//! (`crate::verify::guard_calls`). The guard checks that the scope authority or the wallet signs.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::account::AddressOnly;
use intents_spec::registry::guard_hook::{EXECUTOR_SEED, GUARD_CANCEL};
use intents_spec::AccountRole;

use crate::verify::guard_calls::{action_data, GuardExecutor};

/// The guard checks the authority, the scope, the wallet and the counter. The registry checks only
/// the executor.
#[derive(Accounts)]
pub struct GuardCancel {
    pub guard: AddressOnly,
    #[account(seeds = [EXECUTOR_SEED, guard.address().as_ref()], bump)]
    pub executor: Signer,
    pub authority: Signer,
    pub scope: AddressOnly,
    #[account(mut)]
    pub wallet: AddressOnly,
    #[account(mut)]
    pub counter: AddressOnly,
}

impl GuardCancel {
    /// Calls the guard's cancel with `data`, which names what it removes.
    pub fn call(&self, data: &[u8]) -> Result<()> {
        let executor = GuardExecutor { guard: self.guard.account(), executor: self.executor.account() };
        let roles = [
            (self.authority.account(), AccountRole::ReadonlySigner),
            (self.scope.account(), AccountRole::Readonly),
            (self.wallet.account(), AccountRole::Writable),
            (self.counter.account(), AccountRole::Writable),
        ];

        executor.call(&roles, data)
    }
}

pub fn guard_cancel(ctx: &mut Context<GuardCancel>, action: Vec<u8>) -> Result<()> {
    ctx.accounts.call(&action_data(&GUARD_CANCEL, &action)?)
}
