use anchor_lang::prelude::*;
use sdp_intents_bunker_text::RecentSlot;
use sdp_intents_inner_intent::SLOT_HASHES;

use crate::state::{BunkerV1, BUNKER_SEED, VAULT_SEED};
use crate::BunkerError;

/// Anyone can open a bunker for an owner, because only the owner's signed text moves its funds.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_owner: Address)]
pub struct Open {
    #[account(mut)]
    pub payer: Signer,
    #[account(init, payer = payer, seeds = [BUNKER_SEED, _owner.as_ref()], bump)]
    pub bunker: Account<BunkerV1>,
    pub system_program: Program<System>,
    #[account(address = SLOT_HASHES @ BunkerError::WrongAccount)]
    pub slot_hashes: UncheckedAccount,
}

impl Open {
    pub fn handler(ctx: &mut Context<Self>, owner: Address) -> Result<()> {
        let (_, vault_bump) = anchor_lang::find_program_address(&[VAULT_SEED, owner.as_ref()], &crate::ID);

        let slot_hash = {
            let data = ctx.accounts.slot_hashes.account().try_borrow()?;
            RecentSlot::newest(&data).ok_or(BunkerError::BadData)?.hash
        };

        let address = *ctx.accounts.bunker.address();
        *ctx.accounts.bunker = BunkerV1::opened(owner, &address, &slot_hash, ctx.bumps.bunker, vault_bump);

        Ok(())
    }
}
