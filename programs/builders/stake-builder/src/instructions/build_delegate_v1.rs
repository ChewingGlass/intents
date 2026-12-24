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
use intents_builder::outputs;
use intents_builder::refusal::common::Common;

use anchor_lang::prelude::*;
use intents_builder::account::{is_uninitialized, AddressOnly};
use intents_builder::programs::{CLOCK_SYSVAR, RENT_SYSVAR};
use intents_builder::{Build, CreateAccountWithSeed, Meta};

use crate::refusal::{finish, Refusal, Stop};
use crate::{STAKE_CONFIG, STAKE_HISTORY, STAKE_PROGRAM, VOTE_PROGRAM};

/// `StakeStateV2::size_of()`.
pub const STAKE_ACCOUNT_LEN: u64 = 200;
const STAKE_INITIALIZE: u32 = 0;
const STAKE_DELEGATE: u32 = 2;
/// The count of the owner's stake seeds, `stake:0` to `stake:27`. `read_stakes_v1` lists the same.
pub const SEED_COUNT: u8 = 28;
/// The seed indexes that each `MoreAccounts` round asks for. A new owner needs only the first.
const SEED_ROUNDS: [Range<u8>; 3] = [0..4, 4..12, 12..SEED_COUNT];
/// No unix timestamp, no epoch, and no custodian.
const NO_LOCKUP: [u8; 48] = [0; 48];

/// The accounts of `chewing.glass/stakeProgram.delegate`, in its order.
#[derive(Accounts)]
pub struct BuildDelegateV1 {
    pub owner: AddressOnly,
    #[account(owner = VOTE_PROGRAM)]
    pub validator: AddressOnly,
    pub system_program: Program<System>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuildDelegateV1Args<'a> {
    pub amount: u64,
    pub bumps: &'a [u8],
}

outputs! {
    /// The outputs of `stake.delegate`.
    struct DelegateOutputs {
        stake_account: Address,
    }
}

pub(crate) fn handler(ctx: &mut Context<BuildDelegateV1>, args: BuildDelegateV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;

    finish(build_delegate(&mut build, &ctx.accounts, args.amount), build)
}

fn build_delegate(build: &mut Build<'_>, accounts: &BuildDelegateV1, amount: u64) -> core::result::Result<(), Stop> {
    if amount == 0 {
        return Err(Common::ZeroAmount.into());
    }

    let owner = accounts.owner.address();
    let seed = free_seed(build, owner)?;

    let stake = build.allocate_with_seed_funded_by_payer(&stake_account_at(owner, &seed))?;
    let initialize = [Meta::writable(&stake), Meta::readonly(&RENT_SYSVAR)];
    let delegate = delegate_metas(&stake, accounts.validator.address(), owner);

    build.transfer_lamports(owner, &stake, amount)?;
    build.instruction(&STAKE_PROGRAM, &initialize, &initialize_data(owner))?;
    build.instruction(&STAKE_PROGRAM, &delegate, &STAKE_DELEGATE.to_le_bytes())?;

    Ok(build.outputs(&DelegateOutputs { stake_account: stake })?)
}

/// The first seed whose address holds no account. The build asks for the addresses of each round
/// in turn. An address that someone sent lamports to is still free: the build
/// allocates it, so a transfer can neither block staking nor change the seed of a plan in flight.
fn free_seed(build: &mut Build<'_>, owner: &Address) -> core::result::Result<String, Stop> {
    for round in SEED_ROUNDS {
        let seeds: Vec<String> = round.map(seed).collect();
        let addresses = seeds
            .iter()
            .map(|seed| stake_account_at(owner, seed).address())
            .collect::<core::result::Result<Vec<_>, _>>()?;

        let accounts = build.require_accounts(&addresses)?;

        if let Some((free, _)) = seeds.into_iter().zip(accounts).find(|(_, account)| is_uninitialized(account)) {
            return Ok(free);
        }
    }

    Err(Refusal::NoFreeSeed.into())
}

pub fn seed(index: u8) -> String {
    format!("stake:{index}")
}

pub fn stake_account_at<'a>(owner: &'a Address, seed: &'a str) -> CreateAccountWithSeed<'a> {
    CreateAccountWithSeed { base: owner, seed, space: STAKE_ACCOUNT_LEN, owner: &STAKE_PROGRAM }
}

/// `Initialize` with the owner as the staker and the withdrawer.
fn initialize_data(owner: &Address) -> Vec<u8> {
    [&STAKE_INITIALIZE.to_le_bytes()[..], owner.as_ref(), owner.as_ref(), &NO_LOCKUP].concat()
}

fn delegate_metas(stake: &Address, vote: &Address, owner: &Address) -> [Meta; 6] {
    [
        Meta::writable(stake),
        Meta::readonly(vote),
        Meta::readonly(&CLOCK_SYSVAR),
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
        assert_eq!(SEED_ROUNDS.first().map(|round| round.start), Some(0));
        assert_eq!(seed(0), "stake:0");
    }
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(DelegateOutputs::FIELDS, "chewing.glass/stake.delegate");
    }
}
