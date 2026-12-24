use anchor_lang::prelude::*;
use anchor_lang::IdlAccountType;
use bytemuck::{Pod, Zeroable};
use intents_vector_text::signature::SIGNATURE_BUFFER_SEED;

use intents_owner_schemes::ml_dsa_44::SIGNATURE_LEN;

/// The signature's bytes and nothing else, so `Verify` and the relay know a buffer by its owner and
/// its length.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(transparent)]
pub struct SignatureBuffer(pub [u8; SIGNATURE_LEN]);

impl Owner for SignatureBuffer {
    const OWNER: Address = crate::ID;
}

impl Discriminator for SignatureBuffer {
    const DISCRIMINATOR: &'static [u8] = &[];
}

impl IdlAccountType for SignatureBuffer {}

/// Creates the writer's signature buffer, which holds a signature too long for its `Verify`.
#[derive(Accounts)]
pub struct OpenSignatureBuffer {
    #[account(mut)]
    pub writer: Signer,
    #[account(init, payer = writer, seeds = [SIGNATURE_BUFFER_SEED, writer.address().as_ref()], bump)]
    pub buffer: Account<SignatureBuffer>,
    pub system_program: Program<System>,
}

pub fn open_signature_buffer(_ctx: &mut Context<OpenSignatureBuffer>) -> Result<()> {
    Ok(())
}
