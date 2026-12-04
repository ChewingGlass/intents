//! `delegate`: a new stake account at the owner's first free seed, funded with `amount` and
//! delegated to the vote account. The rent payer funds the rent-exempt minimum and the owner sends
//! `amount`, so the delegation is exactly `amount`.
//!
//! The Stake program accepts the clock, rent, stake history and config accounts in every version,
//! so the instructions name them.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use anchor_lang::prelude::*;
use pinocchio::account::AccountView;
use sdp_intents_builder::account::is_uninitialized;
use sdp_intents_builder::programs::SYSTEM;
use sdp_intents_builder::{Build, CreateAccountWithSeed, Meta};

use crate::refusal::{finish, Refusal, Stop};
use crate::{CLOCK, RENT, STAKE_CONFIG, STAKE_HISTORY, STAKE_PROGRAM, VOTE_PROGRAM};

/// `StakeStateV2::size_of()`.
pub const STAKE_ACCOUNT_LEN: u64 = 200;
const SYSTEM_TRANSFER: u32 = 2;
const STAKE_INITIALIZE: u32 = 0;
const STAKE_DELEGATE: u32 = 2;
/// The seed indexes that each `MoreAccounts` round asks for. A new owner needs only the first.
const SEED_ROUNDS: [Range<u8>; 3] = [0..4, 4..12, 12..28];
/// No unix timestamp, no epoch, and no custodian.
const NO_LOCKUP: [u8; 48] = [0; 48];

/// The accounts of `chewing.glass/stakeProgram.delegate`, in its order.
#[derive(Accounts)]
pub struct BuildDelegateV1 {
    pub owner: UncheckedAccount,
    pub validator: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildDelegateV1Args<'a> {
    pub amount: u64,
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<BuildDelegateV1>, args: BuildDelegateV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <BuildDelegateV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let owner = *ctx.accounts.owner.address();
    let validator = ctx.accounts.validator.account();

    finish(build_delegate(&mut build, &owner, validator, args.amount), build)
}

fn build_delegate(
    build: &mut Build<'_>,
    owner: &Address,
    validator: &AccountView,
    amount: u64,
) -> core::result::Result<(), Stop> {
    if amount == 0 {
        return Err(Refusal::ZeroAmount.into());
    }

    if !validator.owned_by(&VOTE_PROGRAM) {
        return Err(Refusal::NotAVoteAccount.into());
    }

    let Some(seed) = free_seed(build, owner)? else {
        return Ok(());
    };

    let stake = build.create_account_with_seed_funded_by_payer(&stake_account_at(owner, &seed))?;
    let transfer = [Meta::writable_signer(owner), Meta::writable(&stake)];
    let initialize = [Meta::writable(&stake), Meta::readonly(&RENT)];
    let delegate = delegate_metas(&stake, validator.address(), owner);

    build.instruction(&SYSTEM, &transfer, &transfer_data(amount))?;
    build.instruction(&STAKE_PROGRAM, &initialize, &initialize_data(owner))?;
    build.instruction(&STAKE_PROGRAM, &delegate, &STAKE_DELEGATE.to_le_bytes())?;

    build.output(SYSTEM.as_ref());
    build.output(stake.as_ref());

    Ok(())
}

/// The first seed whose address holds no account, or `None` while the builder asks for the
/// addresses of the next round.
fn free_seed(build: &mut Build<'_>, owner: &Address) -> core::result::Result<Option<String>, Stop> {
    for round in SEED_ROUNDS {
        let seeds: Vec<String> = round.map(seed).collect();
        let addresses = seeds
            .iter()
            .map(|seed| stake_account_at(owner, seed).address())
            .collect::<core::result::Result<Vec<_>, _>>()?;

        let Some(accounts) = build.require_accounts(&addresses)? else {
            return Ok(None);
        };

        if let Some(free) = accounts.iter().position(is_free) {
            return Ok(seeds.into_iter().nth(free));
        }
    }

    Err(Refusal::NoFreeSeed.into())
}

/// Anyone can send lamports to a seed's address, and `CreateAccountWithSeed` then fails there. A
/// seed with lamports is not free, so a transfer to it moves the build to the next seed.
fn is_free(account: &AccountView) -> bool {
    #[allow(clippy::disallowed_methods, reason = "a seed's address with lamports refuses the create")]
    let lamports = account.lamports();

    is_uninitialized(account) && lamports == 0
}

pub fn seed(index: u8) -> String {
    format!("stake:{index}")
}

pub fn stake_account_at<'a>(owner: &'a Address, seed: &'a str) -> CreateAccountWithSeed<'a> {
    CreateAccountWithSeed { base: owner, seed, space: STAKE_ACCOUNT_LEN, owner: &STAKE_PROGRAM }
}

fn transfer_data(lamports: u64) -> Vec<u8> {
    [&SYSTEM_TRANSFER.to_le_bytes()[..], &lamports.to_le_bytes()].concat()
}

/// `Initialize` with the owner as the staker and the withdrawer.
fn initialize_data(owner: &Address) -> Vec<u8> {
    [&STAKE_INITIALIZE.to_le_bytes()[..], owner.as_ref(), owner.as_ref(), &NO_LOCKUP].concat()
}

fn delegate_metas(stake: &Address, vote: &Address, owner: &Address) -> [Meta; 6] {
    [
        Meta::writable(stake),
        Meta::readonly(vote),
        Meta::readonly(&CLOCK),
        Meta::readonly(&STAKE_HISTORY),
        Meta::readonly(&STAKE_CONFIG),
        Meta::signer(owner),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_names_the_owner_as_staker_and_withdrawer_with_no_lockup() {
        let owner = Address::new_from_array([7; 32]);
        let data = initialize_data(&owner);

        assert_eq!(data.len(), 116);
        assert_eq!(data.get(..4), Some(&[0, 0, 0, 0][..]));
        assert_eq!(data.get(4..36), Some(&[7; 32][..]));
        assert_eq!(data.get(36..68), Some(&[7; 32][..]));
        assert_eq!(data.get(68..), Some(&[0; 48][..]));
    }

    #[test]
    fn the_seed_rounds_follow_each_other() {
        let ends: Vec<u8> = SEED_ROUNDS.iter().map(|round| round.end).collect();
        let starts: Vec<u8> = SEED_ROUNDS.iter().skip(1).map(|round| round.start).collect();

        assert_eq!(ends.get(..2), Some(starts.as_slice()));
        assert_eq!(seed(0), "stake:0");
    }
}
