use anchor_lang::prelude::*;
use anchor_lang::InstructionData;

use crate::admin::{admits, cancel_unexecuted_texts};
use crate::state::{Bunker, BUNKER_SEED};
use crate::BunkerError;

/// The admin authority clears the owner proposal (`bunker/owner.cancelProposal`). Each other admin
/// call also cancels it, because it moves the epoch that the proposal binds.
#[derive(Accounts)]
pub struct CancelOwnerProposal {
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    /// The handler admits it (`admin::admits`), because the writer needs the witness.
    pub authority: Signer,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone, Copy)]
pub struct CancelOwnerProposalArgs {
    /// The vault that signs while the bunker has no config authority.
    pub vault_index: u8,
}

impl CancelOwnerProposal {
    pub fn handler(ctx: &mut Context<Self>, args: &CancelOwnerProposalArgs) -> Result<()> {
        let bunker = &mut ctx.accounts.bunker;
        let approved = admits(bunker, &ctx.accounts.authority, args.vault_index)?;
        require!(*bunker.owner_proposal() != [0; 32], BunkerError::NoOwnerProposal);

        bunker.clear_owner_proposal(&approved);
        cancel_unexecuted_texts(bunker, &crate::instruction::CancelOwnerProposal { args: *args }.data());

        Ok(())
    }
}
