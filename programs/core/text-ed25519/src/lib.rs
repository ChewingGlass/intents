//! The Vector verifier of Ed25519 owners: a Vector account whose owner signs the text of an intent
//! with an Ed25519 key. `packages/intents/DESIGN.md`, section 4.7, gives the design.
//! `intents-vector-text` parses the requests and builds the text. This program reads the accounts,
//! calls the registry, holds the pause and checks the signature.
//! `text_verifier` holds the handlers that it shares with `text-mldsa44`.

use anchor_lang::prelude::*;

mod scheme;

extern crate alloc;

pub use text_verifier::error;
pub use text_verifier::instructions::InitializePauseArgs;

// The address on every cluster, which `devnet/programs.json` names and ship checks.
declare_id!("3ugByV8AwyDqogygjeoizisxANiNqexbnws2zBzSjjUM");

text_verifier::program!(scheme::Ed25519Text);

/// Each discriminator is one byte. Vector calls `Verify` with the tag 0 and `Expand` with no data,
/// which the entrypoint of `text_verifier::program!` takes before this dispatch.
#[program]
pub mod text_ed25519 {
    use super::*;

    #[discrim = 0]
    #[access_control(text_verifier::instructions::require_top_level())]
    pub fn verify(ctx: &mut Context<Verify>) -> Result<()> {
        text_verifier::instructions::verify::<Verifier, _>(ctx)
    }

    #[discrim = 0x88]
    #[access_control(text_verifier::instructions::require_top_level())]
    pub fn begin_flow_step(ctx: &mut Context<BeginFlowStep>) -> Result<()> {
        text_verifier::instructions::begin_flow_step::<Verifier, _>(ctx)
    }

    #[discrim = 0x80]
    #[access_control(args.check())]
    pub fn initialize_pause(ctx: &mut Context<InitializePause>, args: InitializePauseArgs) -> Result<()> {
        pause::initialize_pause(ctx, args)
    }

    #[discrim = 0x81]
    pub fn pause(ctx: &mut Context<SetPaused>) -> Result<()> {
        pause::set_paused(ctx, true)
    }

    #[discrim = 0x82]
    pub fn unpause(ctx: &mut Context<SetPaused>) -> Result<()> {
        pause::set_paused(ctx, false)
    }

    #[discrim = 0x83]
    #[access_control(state::require_key(&authority))]
    pub fn set_pause_authority(ctx: &mut Context<SetPauseAuthority>, authority: Address) -> Result<()> {
        pause::set_pause_authority(ctx, authority)
    }

    #[discrim = 0x84]
    #[access_control(state::require_key(&admin))]
    pub fn set_pause_admin(ctx: &mut Context<SetPauseAdmin>, admin: Address) -> Result<()> {
        pause::set_pause_admin(ctx, admin)
    }
}

#[cfg(test)]
mod tests;
