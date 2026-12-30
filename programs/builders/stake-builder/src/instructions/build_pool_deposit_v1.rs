//! `pool deposit`: SOL from the owner into an SPL stake pool, for the pool token at the owner's
//! associated token account.
//!
//! The stake pool program refuses a deposit until the pool's epoch update ran in the current
//! epoch. Anyone can run the update. So when the update is due, the build runs it before the
//! deposit: `UpdateValidatorListBalance` over the whole validator list, `UpdateStakePoolBalance`,
//! and `CleanupRemovedValidatorEntries`. The update writes only the pool's accounts: the pool, its
//! validator list, its reserve, its validator and transient stake accounts, its manager fee account
//! and its mint.

use alloc::vec::Vec;
use intents_builder::outputs;
use intents_builder::refusal::common::Common;

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::programs::{CLOCK_SYSVAR, SYSTEM};
use intents_builder::{Build, Meta};
use pinocchio::sysvars::clock::Clock;
use pinocchio::sysvars::Sysvar;

use crate::refusal::{finish, Refusal, Stop};
use crate::stake_pool::{validator_entries, StakePoolHeadV1, ValidatorList, ValidatorStakeInfoV1};
use crate::{SPL_STAKE_POOL, STAKE_HISTORY, STAKE_PROGRAM};

const UPDATE_VALIDATOR_LIST_BALANCE: u8 = 6;
const UPDATE_STAKE_POOL_BALANCE: u8 = 7;
const CLEANUP_REMOVED_VALIDATOR_ENTRIES: u8 = 8;
const DEPOSIT_SOL: u8 = 14;
const NO_MERGE_FALSE: u8 = 0;
/// The program's own client updates 5 validators in each instruction.
const VALIDATORS_PER_UPDATE: usize = 5;
/// A transaction locks at most 64 accounts. Beside the two stake accounts of each validator, the
/// update and the deposit name 15 accounts, and the transaction adds its fee payer and the result
/// account that `execute` passes to the build.
const MAX_TRANSACTION_ACCOUNTS: usize = 64;
const ACCOUNTS_BESIDE_STAKE: usize = 17;
const MAX_UPDATE_VALIDATORS: usize = 23;

#[allow(clippy::arithmetic_side_effects, reason = "a constant that overflows fails the build")]
const _: () = assert!(
    2 * MAX_UPDATE_VALIDATORS + ACCOUNTS_BESIDE_STAKE <= MAX_TRANSACTION_ACCOUNTS
        && 2 * (MAX_UPDATE_VALIDATORS + 1) + ACCOUNTS_BESIDE_STAKE > MAX_TRANSACTION_ACCOUNTS
);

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

pub(crate) fn handler(ctx: &mut Context<BuildPoolDepositV1>, args: BuildPoolDepositV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(build_pool_deposit(&mut build, &ctx.accounts, args.amount), build)
}

fn build_pool_deposit(
    build: &mut Build<'_>,
    accounts: &BuildPoolDepositV1,
    amount: u64,
) -> core::result::Result<(), Stop> {
    if amount == 0 {
        return Err(Common::ZeroAmount.into());
    }

    let pool = &accounts.pool;
    let head = pool.read()?;
    let withdraw_authority = build.program_address(&[pool.address().as_ref(), b"withdraw"], &SPL_STAKE_POOL)?;
    let stake_pool = StakePool { address: pool.address(), head: &head, withdraw_authority };

    if update_due(build, &head)? {
        stake_pool.update(build, &accounts.validator_list)?;
    }

    stake_pool.deposit(build, accounts.owner.address(), amount)?;

    Ok(build.outputs(&LiquidOutputs { liquid_mint: head.pool_mint() })?)
}

outputs! {
    /// The outputs of `stake.liquid`.
    struct LiquidOutputs {
        liquid_mint: Address,
    }
}

/// Whether the build runs the pool's epoch update. The build states its choice, so `execute`
/// builds the same instructions after another transaction runs the update first. The stake pool
/// program accepts an update that already ran. A plan that skips the update fails here when a new
/// epoch started after it, because the stake pool program then refuses the deposit.
fn update_due(build: &mut Build<'_>, head: &StakePoolHeadV1) -> core::result::Result<bool, Stop> {
    let due = Clock::get()?.epoch > head.last_update_epoch();
    let planned = build.stated(due)?.checked_elsewhere();

    if due && !planned {
        return Err(Refusal::PoolUpdateDue.into());
    }

    Ok(planned)
}

struct StakePool<'a> {
    address: &'a Address,
    head: &'a StakePoolHeadV1,
    withdraw_authority: Address,
}

impl StakePool<'_> {
    fn update(&self, build: &mut Build<'_>, validator_list: &Loaded<ValidatorList>) -> core::result::Result<(), Stop> {
        let list = validator_list.address();
        let data = validator_list.data()?;
        let entries = validator_entries(&data)?;

        if entries.len() > MAX_UPDATE_VALIDATORS {
            return Err(Refusal::PoolUpdateTooLarge.into());
        }

        let stake_accounts =
            entries.iter().map(|entry| self.stake_accounts(entry)).collect::<core::result::Result<Vec<_>, _>>()?;
        let starts = (0u32..).step_by(VALIDATORS_PER_UPDATE);

        for (chunk, start) in stake_accounts.chunks(VALIDATORS_PER_UPDATE).zip(starts) {
            let fixed = [
                Meta::readonly(self.address),
                Meta::readonly(&self.withdraw_authority),
                Meta::writable(list),
                Meta::writable(&self.head.reserve()),
                Meta::readonly(&CLOCK_SYSVAR),
                Meta::readonly(&STAKE_HISTORY),
                Meta::readonly(&STAKE_PROGRAM),
            ];
            let metas: Vec<Meta> = fixed.into_iter().chain(chunk.iter().flatten().map(Meta::writable)).collect();
            let data = [&[UPDATE_VALIDATOR_LIST_BALANCE][..], &start.to_le_bytes(), &[NO_MERGE_FALSE]].concat();

            build.instruction(&SPL_STAKE_POOL, &metas, &data)?;
        }

        let balance = [
            Meta::writable(self.address),
            Meta::readonly(&self.withdraw_authority),
            Meta::writable(list),
            Meta::readonly(&self.head.reserve()),
            Meta::writable(&self.head.manager_fee_account()),
            Meta::writable(&self.head.pool_mint()),
            Meta::readonly(&self.head.token_program()),
        ];
        let cleanup = [Meta::readonly(self.address), Meta::writable(list)];

        build.instruction(&SPL_STAKE_POOL, &balance, &[UPDATE_STAKE_POOL_BALANCE])?;
        build.instruction(&SPL_STAKE_POOL, &cleanup, &[CLEANUP_REMOVED_VALIDATOR_ENTRIES])?;

        Ok(())
    }

    /// The validator stake account and the transient stake account of `entry`. The
    /// stake pool program checks each address.
    fn stake_accounts(&self, entry: &ValidatorStakeInfoV1) -> core::result::Result<[Address; 2], ProgramError> {
        let vote = entry.vote_account_address.as_slice();
        let pool = self.address.as_ref();
        let validator = match entry.validator_seed() {
            Some(seed) => find_stake_pool_address(&[vote, pool, seed])?,
            None => find_stake_pool_address(&[vote, pool])?,
        };
        let transient_seeds = [b"transient".as_slice(), vote, pool, &entry.transient_seed_suffix];

        Ok([validator, find_stake_pool_address(&transient_seeds)?])
    }

    fn deposit(&self, build: &mut Build<'_>, owner: &Address, amount: u64) -> core::result::Result<(), Stop> {
        let mint = self.head.pool_mint();
        let token_program = self.head.token_program();
        let pool_tokens = build.create_associated_token_account_idempotent(owner, &mint, &token_program)?;
        let metas = [
            Meta::writable(self.address),
            Meta::readonly(&self.withdraw_authority),
            Meta::writable(&self.head.reserve()),
            Meta::writable_signer(owner),
            Meta::writable(&pool_tokens),
            Meta::writable(&self.head.manager_fee_account()),
            Meta::writable(&pool_tokens),
            Meta::writable(&mint),
            Meta::readonly(&SYSTEM),
            Meta::readonly(&token_program),
        ];
        let data = [&[DEPOSIT_SOL][..], &amount.to_le_bytes()].concat();

        build.instruction(&SPL_STAKE_POOL, &metas, &data)?;

        Ok(())
    }
}

fn find_stake_pool_address(seeds: &[&[u8]]) -> core::result::Result<Address, ProgramError> {
    Address::try_find_program_address(seeds, &SPL_STAKE_POOL)
        .map(|(address, _)| address)
        .ok_or(ProgramError::InvalidSeeds)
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
