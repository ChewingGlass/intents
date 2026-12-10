//! `read_stakes_v1`: the owner's delegated stake accounts at its stake seeds, for the `stake.list`
//! read interface. It builds no instructions. It reads every seed that `build_delegate_v1` can
//! allocate, so a delegation is always in the list.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::account::AccountView;
use pinocchio::sysvars::clock::Clock;
use pinocchio::sysvars::Sysvar;
use sdp_intents_builder::Build;

use crate::instructions::build_delegate_v1::{seed, stake_account_at, SEED_COUNT};
use crate::refusal::{finish, Stop};
use crate::STAKE_PROGRAM;

/// `StakeStateV2::Stake`, then the delegation's voter, stake, activation and deactivation epochs.
const STAKE_STATE: [u8; 4] = 2u32.to_le_bytes();
const VOTER: usize = 124;
const DELEGATED: usize = 156;
const ACTIVATION_EPOCH: usize = 164;
const DEACTIVATION_EPOCH: usize = 172;
/// The deactivation epoch of a stake that is not deactivating.
const NOT_DEACTIVATING: u64 = u64::MAX;

#[derive(Accounts)]
pub struct ReadStakesV1 {
    pub owner: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadStakesV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadStakesV1>, args: ReadStakesV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ReadStakesV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let owner = *ctx.accounts.owner.address();

    finish(read_stakes(&mut build, &owner), build)
}

/// A delegated stake account, as the outputs list it.
struct Delegated {
    account: Address,
    voter: [u8; 32],
    lamports: u64,
    status: &'static str,
}

fn read_stakes(build: &mut Build<'_>, owner: &Address) -> core::result::Result<(), Stop> {
    let seeds: Vec<_> = (0..SEED_COUNT).map(seed).collect();
    let addresses = seeds
        .iter()
        .map(|seed| stake_account_at(owner, seed).address())
        .collect::<core::result::Result<Vec<_>, _>>()?;

    let Some(accounts) = build.require_accounts(&addresses)? else { return Ok(()) };

    let epoch = Clock::get()?.epoch;
    let delegated = accounts
        .iter()
        .map(|account| delegated(account, epoch))
        .collect::<core::result::Result<Vec<_>, ProgramError>>()?;
    let delegated: Vec<Delegated> = delegated.into_iter().flatten().collect();

    build.output_count(delegated.len())?;
    delegated.iter().for_each(|stake| build.output(stake.account.as_ref()));
    build.output_count(delegated.len())?;
    delegated.iter().for_each(|stake| build.output(&stake.voter));
    build.output_count(delegated.len())?;
    delegated.iter().for_each(|stake| build.output(&stake.lamports.to_le_bytes()));
    build.output_count(delegated.len())?;
    delegated.iter().try_for_each(|stake| build.output_bytes(stake.status.as_bytes()))?;

    Ok(())
}

/// The delegation in `account`, or `None` for an address with no delegated stake account.
fn delegated(account: &AccountView, epoch: u64) -> core::result::Result<Option<Delegated>, ProgramError> {
    if !account.owned_by(&STAKE_PROGRAM) {
        return Ok(None);
    }

    let data = account.try_borrow()?;
    let field = |offset: usize| data.get(offset..).and_then(<[u8]>::first_chunk::<8>).copied().map(u64::from_le_bytes);
    let voter = data.get(VOTER..).and_then(<[u8]>::first_chunk::<32>).copied();
    let state = data.first_chunk::<4>();

    let (Some(voter), Some(lamports), Some(activation), Some(deactivation), Some(&STAKE_STATE)) =
        (voter, field(DELEGATED), field(ACTIVATION_EPOCH), field(DEACTIVATION_EPOCH), state)
    else {
        return Ok(None);
    };

    let status = match (deactivation == NOT_DEACTIVATING, activation >= epoch) {
        (false, _) => "deactivating",
        (true, true) => "activating",
        (true, false) => "active",
    };

    Ok(Some(Delegated { account: *account.address(), voter, lamports, status }))
}
