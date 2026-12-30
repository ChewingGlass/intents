//! `pool update`: a part of a stake pool's epoch update, from the first validator that the epoch has
//! not updated, of at most `VALIDATORS_PER_TEXT` validators. The part that reaches the last
//! validator also updates the pool's balance. A pool whose update ran in this epoch is refused, so
//! the person pays no fee for nothing.

use anchor_lang::prelude::*;
use intents_builder::account::{AddressOnly, Loaded};
use intents_builder::Build;
use pinocchio::sysvars::clock::Clock;
use pinocchio::sysvars::Sysvar;

use crate::pool_update::{DueUpdate, StakePool};
use crate::refusal::{finish, Refusal, Stop};
use crate::stake_pool::{validator_entries, StakePoolHeadV1, ValidatorList};

/// The accounts of `solana.org/splStakePool.liquid.update`, in its order.
#[derive(Accounts)]
pub struct BuildPoolUpdateV1 {
    /// The signer of the text, which the update names in no instruction.
    pub owner: AddressOnly,
    pub pool: Loaded<StakePoolHeadV1>,
    #[account(address = pool.read()?.validator_list())]
    pub validator_list: Loaded<ValidatorList>,
    pub system_program: Program<System>,
    /// The result account, which `execute` passes writable. `finish` then writes the update there.
    pub result: AddressOnly,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildPoolUpdateV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildPoolUpdateV1>, args: BuildPoolUpdateV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(build_pool_update(&mut build, &ctx.accounts), build)
}

fn build_pool_update(build: &mut Build<'_>, accounts: &BuildPoolUpdateV1) -> core::result::Result<(), Stop> {
    let head = accounts.pool.read()?;
    let data = accounts.validator_list.data()?;
    let entries = validator_entries(&data)?;
    let due = DueUpdate::of(&head, entries, Clock::get()?.epoch).ok_or(Refusal::PoolCurrent)?;

    // The stake pool program checks each validator's index and stake accounts.
    let first_due = build.stated(u64::try_from(due.first_due()).map_err(|_| ProgramError::InvalidAccountData)?)?;
    let first_due = usize::try_from(first_due.checked_elsewhere()).map_err(|_| ProgramError::InvalidAccountData)?;
    let part = due.next_text(first_due);
    let pool = StakePool::new(build, accounts.pool.address(), &head)?;

    pool.update_validators(build, entries, part.clone())?;
    if due.ends_at(part.end) {
        pool.update_balance(build)?;
    }

    Ok(())
}
