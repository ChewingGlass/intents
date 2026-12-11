use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::InstructionData;
use sdp_intents_bunker_text::{ScopeChangeError, ScopeMode, ScopeNarrowing, ScopeWidening};

use crate::admin::{admits, cancel_unexecuted_texts};
use crate::scope_entries;
use crate::state::{Bunker, BUNKER_SEED};
use crate::BunkerError;

/// The admin authority changes the scope. `widen_scope` (`bunker/scope.widen`) adds entries and can
/// make a scoped vault open, and the authority pays their rent. `narrow_scope`
/// (`bunker/scope.narrow`) removes entries and can make an open vault scoped, and the authority gets
/// back their rent. The instruction fixes the direction, so no argument makes a narrowing add.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_vault_index: u8)]
pub struct ChangeScope {
    #[account(mut, seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(mut, constraint = admits(&bunker, &authority, _vault_index).is_ok() @ BunkerError::WrongAuthority)]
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

/// Each name is a rule in its canonical form. `mode` is the mode after the change, `open` or
/// `scoped`.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone)]
pub struct NarrowScopeArgs {
    /// The vault that signs while the bunker has no config authority.
    pub vault_index: u8,
    pub remove: Vec<String>,
    pub mode: String,
}

impl ChangeScope {
    pub fn widen(ctx: &mut Context<Self>, args: &WidenScopeArgs) -> Result<()> {
        let accounts = &mut ctx.accounts;
        let added = scope_entries::named(&args.add)?;
        let widening =
            ScopeWidening::new(accounts.bunker.scope_mode()?, &added.rules, mode(&args.mode)?).map_err(refusal)?;

        scope_entries::insert(&mut accounts.bunker, &mut accounts.authority, &added.entries)?;
        accounts.finish(widening.mode(), &crate::instruction::WidenScope { args: args.clone() }.data());

        Ok(())
    }

    pub fn narrow(ctx: &mut Context<Self>, args: &NarrowScopeArgs) -> Result<()> {
        let accounts = &mut ctx.accounts;
        let removed = scope_entries::named(&args.remove)?;
        let narrowing =
            ScopeNarrowing::new(accounts.bunker.scope_mode()?, &removed.rules, mode(&args.mode)?).map_err(refusal)?;

        scope_entries::remove(&mut accounts.bunker, &accounts.authority, &removed.entries)?;
        accounts.finish(narrowing.mode(), &crate::instruction::NarrowScope { args: args.clone() }.data());

        Ok(())
    }

    /// Records the mode after the change. `instruction_data` is the call's data, which
    /// `cancel_unexecuted_texts` hashes.
    fn finish(&mut self, mode: ScopeMode, instruction_data: &[u8]) {
        self.bunker.scope_mode = mode.get();
        cancel_unexecuted_texts(&mut self.bunker, instruction_data);
    }
}

fn mode(name: &str) -> Result<ScopeMode> {
    name.parse::<ScopeMode>().map_err(|_| BunkerError::BadData.into())
}

fn refusal(error: ScopeChangeError) -> Error {
    match error {
        ScopeChangeError::WrongDirection => BunkerError::WrongScopeDirection.into(),
        ScopeChangeError::NoChange => BunkerError::NoScopeChange.into(),
    }
}
