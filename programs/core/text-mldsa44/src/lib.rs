//! The Vector verifier of ML-DSA-44 owners: a Vector account whose owner signs the text of an intent
//! with an ML-DSA-44 key. `packages/intents/DESIGN.md`, section 4.7, gives the design.
//! `intents-vector-text` parses the requests and builds the text. This program reads the accounts,
//! calls the registry, holds the pause and the signature buffers, and checks the signature.
//! `text_verifier` holds the handlers that it shares with `text-ed25519`.

use anchor_lang::prelude::*;

pub mod instructions;
mod scheme;

extern crate alloc;

pub use instructions::*;
pub use scheme::PREPARED_KEY_PADDING;
pub use text_verifier::error;
pub use text_verifier::instructions::InitializePauseArgs;

// The address on every cluster, which `devnet/programs.json` names and ship checks.
declare_id!("AQyBAuaRS9XeuedCB4Eqj7ZJVij3sM58RFwow5boKUTa");

text_verifier::program!(scheme::MlDsa44Text);

/// Each discriminator is one byte. Vector calls `Verify` with the tag 0 and `Expand` with no data,
/// which the entrypoint of `text_verifier::program!` takes before this dispatch.
#[program]
pub mod text_mldsa44 {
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

    #[discrim = 0x85]
    pub fn open_signature_buffer(ctx: &mut Context<OpenSignatureBuffer>) -> Result<()> {
        instructions::open_signature_buffer(ctx)
    }

    #[discrim = 0x86]
    pub fn write_signature_buffer(
        ctx: &mut Context<WriteSignatureBuffer>,
        args: WriteSignatureBufferArgs<'_>,
    ) -> Result<()> {
        instructions::write_signature_buffer(ctx, args)
    }

    #[discrim = 0x87]
    pub fn close_signature_buffer(ctx: &mut Context<CloseSignatureBuffer>) -> Result<()> {
        instructions::close_signature_buffer(ctx)
    }
}

#[cfg(test)]
mod tests;
