//! The Vector verifier of ML-DSA-44 owners: a Vector account whose owner signs the text of an intent
//! with an ML-DSA-44 key. `packages/intents/DESIGN.md`, section 4.7, gives the design.
//! `intents-vector-text` parses the requests and builds the text. This program reads the accounts,
//! calls the registry, holds the pause and the signature buffers, and checks the signature.
//! `text_verifier` holds the handlers that it shares with `text-ed25519`.

use anchor_lang::prelude::*;

mod scheme;

extern crate alloc;

pub use intents_owner_schemes::ml_dsa_44::PREPARED_KEY_PADDING;
pub use text_verifier::error;
pub use text_verifier::instructions::InitializePauseArgs;
pub use text_verifier::signature_buffer::WriteSignatureBufferArgs;

// The address on every cluster, which `devnet/programs.json` names and ship checks.
declare_id!("AQyBAuaRS9XeuedCB4Eqj7ZJVij3sM58RFwow5boKUTa");

text_verifier::program!(scheme::MlDsa44Text, pause_bump = 254, signature_buffer);

/// Each discriminator is one byte. Vector calls `Verify` with the tag 0 and `Expand` with no data,
/// which the entrypoint of `text_verifier::program!` takes before this dispatch.
#[program]
pub mod text_mldsa44 {
    use super::*;

    #[discrim = 0]
    pub fn verify(ctx: &mut Context<Verify>) -> Result<()> {
        vector::verify(ctx)
    }

    #[discrim = 0x80]
    pub fn initialize_pause(ctx: &mut Context<InitializePause>, args: InitializePauseArgs) -> Result<()> {
        pause::initialize_pause(ctx, args)
    }

    #[discrim = 0x81]
    pub fn pause(ctx: &mut Context<Pause>) -> Result<()> {
        pause::pause(ctx)
    }

    #[discrim = 0x82]
    pub fn unpause(ctx: &mut Context<Unpause>) -> Result<()> {
        pause::unpause(ctx)
    }

    #[discrim = 0x83]
    pub fn set_pause_authority(ctx: &mut Context<SetPauseAuthority>, authority: Address) -> Result<()> {
        pause::set_pause_authority(ctx, authority)
    }

    #[discrim = 0x84]
    pub fn set_pause_admin(ctx: &mut Context<SetPauseAdmin>, admin: Address) -> Result<()> {
        pause::set_pause_admin(ctx, admin)
    }

    #[discrim = 0x85]
    pub fn open_signature_buffer(ctx: &mut Context<OpenSignatureBuffer>) -> Result<()> {
        signature_buffer::open_signature_buffer(ctx)
    }

    #[discrim = 0x86]
    pub fn write_signature_buffer(
        ctx: &mut Context<WriteSignatureBuffer>,
        args: WriteSignatureBufferArgs<'_>,
    ) -> Result<()> {
        signature_buffer::write_signature_buffer(ctx, args)
    }

    #[discrim = 0x87]
    pub fn close_signature_buffer(ctx: &mut Context<CloseSignatureBuffer>) -> Result<()> {
        signature_buffer::close_signature_buffer(ctx)
    }
}

#[cfg(test)]
mod tests;
