use alloc::vec;

use anchor_lang::prelude::*;
use bytemuck::Zeroable;
use intents_accounts::account::AddressOnly;
use intents_accounts::stored::{create_with_tail, MaybeCreated};
use intents_spec::registry::guard::{
    CallPhase, DebtV1, GuardCounterDoc, HoldingV1, ScheduledV1, StampV1, GUARD_CONFIG_VERSION, GUARD_COUNTER_LEN,
};
use intents_spec::registry::scope::GUARD_COUNTER_SEED;
use intents_spec::wire::{Builder, Checked, PodU64};

use crate::error::GuardError;
use crate::state::{
    address, config_scope, Config, Counter, CounterV2, RegistryScope, MAX_MINTS, MAX_SCHEDULED, MAX_TIMINGS,
    MAX_TRACKED,
};

/// Anyone creates the counter of a wallet under a scope that has a config. The counter holds a slot
/// for each rule that a config can hold, so a later change of the config needs no new counter. A
/// counter that exists stays as it is, so one step can set a rule and register whatever the state.
#[derive(Accounts)]
pub struct Register {
    #[account(mut)]
    pub payer: Signer,
    pub scope: RegistryScope,
    #[account(constraint = config_scope(&config)? == *scope.address() @ GuardError::WrongScope)]
    pub config: Config,
    pub wallet: AddressOnly,
    #[account(mut, seeds = [GUARD_COUNTER_SEED, scope.address().as_ref(), wallet.address().as_ref()], bump)]
    pub counter: MaybeCreated<Counter>,
    pub system_program: Program<System>,
}

pub fn register(ctx: &mut Context<Register>) -> Result<()> {
    let Register { payer, scope, wallet, counter, .. } = &mut ctx.accounts;
    let MaybeCreated::Missing(view) = counter else { return Ok(()) };
    let (scope_key, wallet_key) = (scope.address().to_bytes(), wallet.address().to_bytes());
    let seeds: [&[u8]; 4] = [GUARD_COUNTER_SEED, &scope_key, &wallet_key, &[ctx.bumps.counter]];
    let mut created =
        create_with_tail(view, payer, CounterV2 { reserved: [0; 8] }, GUARD_COUNTER_LEN, &seeds, &crate::ID)?;

    let document = Builder::<GuardCounterDoc> {
        version: GUARD_CONFIG_VERSION,
        phase: Checked::new(CallPhase::Idle),
        step_count: 0,
        scope: address(scope.account()),
        wallet: address(wallet.account()),
        tracked_hash: [0; 32],
        slot: PodU64::new(0),
        holdings: &vec![HoldingV1::zeroed(); MAX_TRACKED],
        debts: &vec![DebtV1::zeroed(); MAX_MINTS],
        cooldowns: &vec![StampV1::zeroed(); MAX_TIMINGS],
        scheduled: &vec![ScheduledV1::zeroed(); MAX_SCHEDULED],
        pool: &[],
    };

    document.write_head(created.as_mut_slice()).map_err(|_| GuardError::WrongVersion.into())
}
