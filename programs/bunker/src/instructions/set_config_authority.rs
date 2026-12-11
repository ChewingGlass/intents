use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_bunker_text::ConfigAuthority;

use crate::admin::{admits, cancel_unexecuted_texts};
use crate::state::{Bunker, BUNKER_SEED};
use crate::BunkerError;

/// The admin authority sets or clears the config authority (`bunker/configAuthority.set`). While
/// the bunker has none, a vault sets one through the owner's admin intent. Once one is set, only it
/// changes or clears it.
#[derive(Accounts)]
pub struct SetConfigAuthority {
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    /// The handler admits it (`admin::admits`), because the writer needs the witness.
    pub authority: Signer,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone, Copy)]
pub struct SetConfigAuthorityArgs {
    /// The vault that signs while the bunker has no config authority.
    pub vault_index: u8,
    /// `None` gives the admin instructions back to the owner's admin intents.
    pub config_authority: Option<Address>,
}

impl SetConfigAuthority {
    pub fn handler(ctx: &mut Context<Self>, args: &SetConfigAuthorityArgs) -> Result<()> {
        let accounts = &mut ctx.accounts;
        let approved = admits(&accounts.bunker, &accounts.authority, args.vault_index)?;
        let key = args.config_authority.map(|key| sdp_intents_spec::Address(key.to_bytes()));
        let authority = ConfigAuthority::of(key).ok_or(BunkerError::BadData)?;
        require!(accounts.bunker.config_authority() != authority, BunkerError::NoSettingsChange);

        accounts.bunker.set_config_authority(authority, &approved);
        cancel_unexecuted_texts(&mut accounts.bunker, &crate::instruction::SetConfigAuthority { args: *args }.data());

        Ok(())
    }
}
