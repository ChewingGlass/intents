use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_bunker_text::{ScopeChangeError, ScopeMode, ScopeWidening};

use crate::admin::{admits, cancel_unexecuted_texts};
use crate::scope_entries;
use crate::state::{Bunker, BUNKER_SEED};
use crate::BunkerError;

/// The admin authority adds entries to the scope, and can make a scoped vault open
/// (`bunker/scope.widen`). The authority pays the rent of the entries.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_vault_index: u8)]
pub struct WidenScope {
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(mut, constraint = admits(&bunker, authority.address(), _vault_index) @ BunkerError::WrongAuthority)]
    pub authority: Signer,
    pub system_program: Program<System>,
}

/// Each name is a rule in its canonical form, such as `interface:chewing.glass/token.transfer@^1`.
/// `mode` is the mode after the change, `open` or `scoped`.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone)]
pub struct WidenScopeArgs {
    /// The vault that signs while the bunker has no config authority.
    pub vault_index: u8,
    pub add: Vec<String>,
    pub mode: String,
}

impl WidenScope {
    pub fn handler(ctx: &mut Context<Self>, args: &WidenScopeArgs) -> Result<()> {
        let accounts = &mut ctx.accounts;
        let mode = args.mode.parse::<ScopeMode>().map_err(|_| BunkerError::BadData)?;
        let added = scope_entries::named(&args.add)?;
        let widening = ScopeWidening::new(accounts.bunker.scope_mode()?, &added.rules, mode).map_err(refusal)?;

        scope_entries::insert(&mut accounts.bunker, &mut accounts.authority, &added.entries)?;
        accounts.bunker.scope_mode = widening.mode().get();
        cancel_unexecuted_texts(&mut accounts.bunker, &crate::instruction::WidenScope { args: args.clone() }.data());

        Ok(())
    }
}

pub(crate) fn refusal(error: ScopeChangeError) -> Error {
    match error {
        ScopeChangeError::WrongDirection => BunkerError::WrongScopeDirection.into(),
        ScopeChangeError::NoChange => BunkerError::NoScopeChange.into(),
    }
}
