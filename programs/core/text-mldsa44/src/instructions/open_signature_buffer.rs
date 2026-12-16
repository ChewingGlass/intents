use anchor_lang::prelude::*;
use intents_vector_text::signature::SIGNATURE_BUFFER_SEED;

use crate::scheme::SIGNATURE_LEN;

/// Creates the writer's signature buffer, which holds a signature too long for its `Verify`. The
/// buffer is the signature's bytes and nothing else, so `Verify` and the relay know it by its owner
/// and its length.
#[derive(Accounts)]
pub struct OpenSignatureBuffer {
    #[account(mut)]
    pub writer: Signer,
    #[account(init, payer = writer, space = SIGNATURE_LEN, seeds = [SIGNATURE_BUFFER_SEED, writer.address().as_ref()], bump)]
    pub buffer: UncheckedAccount,
    pub system_program: Program<System>,
}

pub fn open_signature_buffer(_ctx: &mut Context<OpenSignatureBuffer>) -> Result<()> {
    Ok(())
}
