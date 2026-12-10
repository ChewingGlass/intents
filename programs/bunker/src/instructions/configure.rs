use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_bunker_text::MessageAge;

use crate::admin::{admits, cancel_unexecuted_texts};
use crate::state::{Bunker, BUNKER_SEED};
use crate::BunkerError;

/// The admin authority sets the longest window of the owner's texts (`bunker/settings.configure`).
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_vault_index: u8)]
pub struct Configure {
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(constraint = admits(&bunker, authority.address(), _vault_index) @ BunkerError::WrongAuthority)]
    pub authority: Signer,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone, Copy)]
pub struct ConfigureArgs {
    /// The vault that signs while the bunker has no config authority.
    pub vault_index: u8,
    pub max_message_age_seconds: u32,
}

impl Configure {
    pub fn handler(ctx: &mut Context<Self>, args: &ConfigureArgs) -> Result<()> {
        let maximum = MessageAge::try_from(args.max_message_age_seconds).map_err(|_| BunkerError::InvalidWindow)?;
        let bunker = &mut ctx.accounts.bunker;
        require!(bunker.max_message_age.get()? != maximum, BunkerError::NoSettingsChange);

        bunker.max_message_age = maximum.into();
        cancel_unexecuted_texts(bunker, &crate::instruction::Configure { args: *args }.data());

        Ok(())
    }
}
