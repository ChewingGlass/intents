use anchor_lang::prelude::*;
use intents_vector_text::signature::SIGNATURE_BUFFER_SEED;

use super::SignatureBuffer;

/// The writer closes its buffer for the rent.
#[derive(Accounts)]
pub struct CloseSignatureBuffer {
    #[account(mut)]
    pub writer: Signer,
    #[account(mut, close = writer, seeds = [SIGNATURE_BUFFER_SEED, writer.address().as_ref()], bump)]
    pub buffer: Account<SignatureBuffer>,
}

pub fn close_signature_buffer(_ctx: &mut Context<CloseSignatureBuffer>) -> Result<()> {
    Ok(())
}
