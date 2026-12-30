//! `pool deposit`: SOL from the owner into an SPL stake pool, for the pool token at the owner's
//! associated token account.
//!
//! The stake pool program refuses a deposit until the pool's epoch update ran in the current
//! epoch. When the update is due and fits the deposit's text, the build runs it before the deposit.
//! A longer update does not fit, so the build refuses, and names the pool's update action
//! (`solana.org/stake.liquid.update`) with the count of texts that it takes.

use intents_builder::outputs;
use intents_builder::refusal::common::Common;
use intents_builder::run_first::{RunFirst, RunFirstValue};

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};
use pinocchio::sysvars::clock::Clock;
use pinocchio::sysvars::Sysvar;

use crate::pool_update::{DueUpdate, StakePool};
use intents_builder::refusal::Refuses as _;

use crate::refusal::{finish, Refusal, Stop};
use crate::stake_pool::{validator_entries, StakePoolHeadV1, ValidatorList};
use crate::SPL_STAKE_POOL;

const DEPOSIT_SOL: u8 = 14;
/// The action that runs the pool's update, which the refusal names.
pub const UPDATE_INTERFACE: &str = "solana.org/stake.liquid.update@^1";
/// The most validators whose update runs inside the deposit's text. A Vector text of the deposit
/// names 30 accounts beside the two stake accounts of each validator (`registry` test
/// `vector::stale_pool`), and a v1 transaction holds 64. The rest leaves room for the guard counter
/// that a text can register before it.
pub const INLINE_VALIDATORS: usize = 12;
const DEPOSIT_TEXT_ACCOUNTS: usize = 30;
const MAX_TRANSACTION_ACCOUNTS: usize = 64;

#[allow(clippy::arithmetic_side_effects, reason = "a constant that overflows fails the build")]
const _: () = assert!(DEPOSIT_TEXT_ACCOUNTS + 2 * INLINE_VALIDATORS + 10 <= MAX_TRANSACTION_ACCOUNTS);

/// The accounts of `chewing.glass/splStakePool.liquid`, in its order.
#[derive(Accounts)]
pub struct BuildPoolDepositV1 {
    pub owner: AddressOnly,
    pub pool: Loaded<StakePoolHeadV1>,
    #[account(address = pool.read()?.validator_list())]
    pub validator_list: Loaded<ValidatorList>,
    pub system_program: Program<System>,
    /// The `liquidMint` output's account. The build names the mint that the pool holds.
    pub pool_mint: AddressOnly,
    /// The result account, which `execute` passes writable. `finish` then writes the deposit there.
    pub result: AddressOnly,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildPoolDepositV1Args<'a> {
    pub amount: u64,
    pub bumps: &'a [u8],
}

/// What the build did: the deposit, or nothing until the person runs the pool's update.
enum Deposit {
    Built,
    UpdateFirst { texts: u8 },
}

pub(crate) fn handler(ctx: &mut Context<BuildPoolDepositV1>, args: BuildPoolDepositV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    match build_pool_deposit(&mut build, &ctx.accounts, args.amount) {
        Ok(Deposit::UpdateFirst { texts }) => update_first(build, ctx.accounts.pool.address(), texts),
        built => finish(built.map(|_| ()), build),
    }
}

fn build_pool_deposit(
    build: &mut Build<'_>,
    accounts: &BuildPoolDepositV1,
    amount: u64,
) -> core::result::Result<Deposit, Stop> {
    if amount == 0 {
        return Err(Common::ZeroAmount.into());
    }

    let head = accounts.pool.read()?;
    let data = accounts.validator_list.data()?;
    let entries = validator_entries(&data)?;
    let pool = StakePool::new(build, accounts.pool.address(), &head)?;
    let due = DueUpdate::of(&head, entries, Clock::get()?.epoch);

    match (due, update_inline(build, due, entries.len())?) {
        (_, true) => {
            pool.update_validators(build, entries, 0..entries.len())?;
            pool.update_balance(build)?;
        }
        (Some(due), false) => {
            let texts = u8::try_from(due.texts()).unwrap_or(u8::MAX);

            return Ok(Deposit::UpdateFirst { texts });
        }
        (None, false) => {}
    }

    deposit(build, &pool, accounts.owner.address(), amount)?;
    build.outputs(&LiquidOutputs { liquid_mint: head.pool_mint() })?;

    Ok(Deposit::Built)
}

outputs! {
    /// The outputs of `stake.liquid`.
    struct LiquidOutputs {
        liquid_mint: Address,
    }
}

/// Whether the build runs the pool's epoch update inside the deposit. The build states its choice,
/// so `execute` builds the same instructions after another transaction runs the update first, and
/// the stake pool program accepts an update that already ran. A plan without the update finds it due
/// again when a new epoch started after the plan, and then refuses like a plan of a long update.
fn update_inline(build: &mut Build<'_>, due: Option<DueUpdate>, validators: usize) -> core::result::Result<bool, Stop> {
    let fits = due.is_some() && validators <= INLINE_VALIDATORS;

    Ok(build.stated(fits)?.checked_elsewhere())
}

/// Refuses the deposit until the person runs the pool's update `texts` times. In executed mode it
/// fails the instruction, as any refusal does.
fn update_first(build: Build<'_>, pool: &Address, texts: u8) -> Result<()> {
    let refusal = Refusal::PoolUpdateDue.text();
    let inputs = [("pool", RunFirstValue::Address(*pool))];
    let action = RunFirst { interface: UPDATE_INTERFACE, inputs: &inputs, times: texts };

    Ok(build.refuse_running_first(refusal.code, refusal.message, &action)?)
}

fn deposit(
    build: &mut Build<'_>,
    pool: &StakePool<'_>,
    owner: &Address,
    amount: u64,
) -> core::result::Result<(), Stop> {
    let mint = pool.head.pool_mint();
    let token_program = pool.head.token_program();
    let pool_tokens = build.create_associated_token_account_idempotent(owner, &mint, &token_program)?;
    let metas = [
        Meta::writable(pool.address),
        Meta::readonly(&pool.withdraw_authority),
        Meta::writable(&pool.head.reserve()),
        Meta::writable_signer(owner),
        Meta::writable(&pool_tokens),
        Meta::writable(&pool.head.manager_fee_account()),
        Meta::writable(&pool_tokens),
        Meta::writable(&mint),
        Meta::readonly(&SYSTEM),
        Meta::readonly(&token_program),
    ];
    let data = [&[DEPOSIT_SOL][..], &amount.to_le_bytes()].concat();

    build.instruction(&SPL_STAKE_POOL, &metas, &data)?;

    Ok(())
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(LiquidOutputs::FIELDS, "solana.org/stake.liquid");
    }
}
