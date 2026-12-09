use anchor_lang::prelude::*;

use crate::state::{Bunker, WalletLookupV1, BUNKER_SEED, VAULT_SEED, WALLET_LOOKUP_SEED, WALLET_LOOKUP_VERSION};
use crate::BunkerError;

#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_vault_index: u8)]
pub struct RegisterWallet {
    #[account(mut)]
    pub payer: Signer,
    #[account(seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(seeds = [VAULT_SEED, bunker.address().as_ref(), core::slice::from_ref(&_vault_index)], bump)]
    pub vault: UncheckedAccount,
    #[account(init, payer = payer, seeds = [WALLET_LOOKUP_SEED, vault.address().as_ref()], bump)]
    pub lookup: Account<WalletLookupV1>,
    pub system_program: Program<System>,
}

impl RegisterWallet {
    pub fn handler(ctx: &mut Context<Self>, vault_index: u8) -> Result<()> {
        let bunker = *ctx.accounts.bunker.address();
        let lookup = &mut *ctx.accounts.lookup;
        lookup.version = WALLET_LOOKUP_VERSION;
        lookup.bunker = bunker;
        lookup.vault_index = vault_index;
        lookup.bump = ctx.bumps.lookup;
        lookup.reserved = [0; 5];

        Ok(())
    }
}
