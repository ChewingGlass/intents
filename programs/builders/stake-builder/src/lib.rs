//! Builds native stake delegations for the `chewing.glass/stakeProgram.delegate` implementation of
//! `chewing.glass/stake.delegate`, with the instruction layouts that every version of the Stake
//! program accepts. `build_pool_deposit_v1` builds SPL stake pool deposits for
//! `solana.org/splStakePool.liquid`, and `build_pool_update_v1` a part of a pool's epoch update for
//! `solana.org/splStakePool.liquid.update`.
//!
//! The stake account is at a seed of the owner (`CreateAccountWithSeed`), so the owner signs for it,
//! and a PDA owner such as a Vector wallet needs no new keypair. The seed is `stake:<n>` for the first
//! `n` whose address holds no account. The owner is the staker and the withdrawer, with no lockup.
//! `read_stakes_v1` lists the delegations at the same seeds for `chewing.glass/stakeProgram.list`.

#![cfg_attr(not(feature = "idl-build"), no_std)]

extern crate alloc;

mod instructions;
mod pool_update;
pub mod refusal;
mod stake_pool;

use anchor_lang::prelude::*;

pub use instructions::*;

declare_id!("StakvrG4XjXkQ9GQYVstZNXQ6fA3eHtJQ4CrrfmzjiA");

pub const STAKE_PROGRAM: Address = Address::from_str_const("Stake11111111111111111111111111111111111111");
pub const VOTE_PROGRAM: Address = Address::from_str_const("Vote111111111111111111111111111111111111111");
pub const STAKE_CONFIG: Address = Address::from_str_const("StakeConfig11111111111111111111111111111111");
pub const STAKE_HISTORY: Address = Address::from_str_const("SysvarStakeHistory1111111111111111111111111");
pub const SPL_STAKE_POOL: Address = Address::from_str_const("SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy");

#[program]
pub mod stake_builder {
    use super::*;

    pub fn build_delegate_v1(ctx: &mut Context<BuildDelegateV1>, args: BuildDelegateV1Args<'_>) -> Result<()> {
        instructions::build_delegate_v1::handler(ctx, args)
    }

    pub fn build_pool_deposit_v1(
        ctx: &mut Context<BuildPoolDepositV1>,
        args: BuildPoolDepositV1Args<'_>,
    ) -> Result<()> {
        instructions::build_pool_deposit_v1::handler(ctx, args)
    }

    pub fn build_pool_update_v1(ctx: &mut Context<BuildPoolUpdateV1>, args: BuildPoolUpdateV1Args<'_>) -> Result<()> {
        instructions::build_pool_update_v1::handler(ctx, args)
    }

    pub fn read_stakes_v1(ctx: &mut Context<ReadStakesV1>, args: ReadStakesV1Args<'_>) -> Result<()> {
        instructions::read_stakes_v1::handler(ctx, args)
    }
}
