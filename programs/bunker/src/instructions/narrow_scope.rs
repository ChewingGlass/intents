use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_bunker_text::{ScopeMode, ScopeNarrowing};

use super::widen_scope::refusal;
use crate::admin::{admits, cancel_unexecuted_texts};
use crate::scope_entries;
use crate::state::{Bunker, BUNKER_SEED};
use crate::BunkerError;

/// The admin authority removes entries from the scope, and can make an open vault scoped
/// (`bunker/scope.narrow`). It never adds an entry. The authority gets back the rent of the entries.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_vault_index: u8)]
pub struct NarrowScope {
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(mut, constraint = admits(&bunker, authority.address(), _vault_index) @ BunkerError::WrongAuthority)]
    pub authority: Signer,
    pub system_program: Program<System>,
}

/// Each name is a rule in its canonical form. `mode` is the mode after the change, `open` or
/// `scoped`.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone)]
pub struct NarrowScopeArgs {
    /// The vault that signs while the bunker has no config authority.
    pub vault_index: u8,
    pub remove: Vec<String>,
    pub mode: String,
}

impl NarrowScope {
    pub fn handler(ctx: &mut Context<Self>, args: &NarrowScopeArgs) -> Result<()> {
        let accounts = &mut ctx.accounts;
        let mode = args.mode.parse::<ScopeMode>().map_err(|_| BunkerError::BadData)?;
        let removed = scope_entries::named(&args.remove)?;
        let narrowing = ScopeNarrowing::new(accounts.bunker.scope_mode()?, &removed.rules, mode).map_err(refusal)?;

        scope_entries::remove(&mut accounts.bunker, &accounts.authority, &removed.entries)?;
        accounts.bunker.scope_mode = narrowing.mode().get();
        cancel_unexecuted_texts(&mut accounts.bunker, &crate::instruction::NarrowScope { args: args.clone() }.data());

        Ok(())
    }
}
