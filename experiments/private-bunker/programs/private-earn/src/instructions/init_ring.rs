//! `init_ring`: registers the program's ring with the pool. The pool takes the ring config's
//! authority from the creator and lets that authority pause the ring. Only the program's upgrade
//! authority creates it, so nobody else can take that role first.

use anchor_lang::prelude::*;
use intents_spec::chain::loader::program_data_authority;

use crate::error::PrivateEarnError;
use crate::pool::{CREATE_RING_CONFIG, POOL};
use crate::pool_cpi::OuterSigners;
use crate::RING_AUTH_SEED;

const UPGRADEABLE_LOADER: Address = Address::new_from_array(intents_spec::chain::loader::LOADER.0);

#[derive(Accounts)]
pub struct InitRing {
    #[account(mut)]
    pub authority: Signer,
    #[account(
        seeds = [crate::ID.as_ref()],
        seeds::program = UPGRADEABLE_LOADER,
        bump,
        owner = UPGRADEABLE_LOADER @ PrivateEarnError::WrongAccount,
        constraint = upgrade_authority(&program_data)? == *authority.address()
            @ PrivateEarnError::WrongUpgradeAuthority,
    )]
    pub program_data: UncheckedAccount,
    pub protocol_config: UncheckedAccount,
    #[account(mut, seeds = [RING_AUTH_SEED], bump)]
    pub ring_config: UncheckedAccount,
    pub system_program: Program<System>,
    #[account(address = POOL @ PrivateEarnError::WrongAccount)]
    pub pool: UncheckedAccount,
}

impl InitRing {
    pub fn handler(ctx: &mut Context<Self>) -> Result<()> {
        let accounts = &ctx.accounts;
        let data = [&[CREATE_RING_CONFIG][..], crate::ID.as_ref(), accounts.authority.address().as_ref()].concat();
        let pool_accounts = [
            *accounts.authority.account(),
            *accounts.protocol_config.account(),
            *accounts.ring_config.account(),
            *accounts.system_program.account(),
        ];

        crate::pool_cpi::invoke_signed(
            &POOL,
            &pool_accounts,
            &data,
            &[&[RING_AUTH_SEED, &[ctx.bumps.ring_config]]],
            OuterSigners::Payer,
        )
    }
}

/// The upgrade authority that a `ProgramData` account names. A program without one fails.
fn upgrade_authority(program_data: &UncheckedAccount) -> Result<Address> {
    let data = program_data.try_borrow()?;
    let authority = program_data_authority(&data).ok_or(PrivateEarnError::WrongAccount)?;

    Ok(Address::new_from_array(*authority))
}
