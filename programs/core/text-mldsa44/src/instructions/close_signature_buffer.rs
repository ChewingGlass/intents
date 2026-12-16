use anchor_lang::prelude::*;
use intents_vector_text::signature::SIGNATURE_BUFFER_SEED;

/// The writer closes its buffer for the rent.
#[derive(Accounts)]
pub struct CloseSignatureBuffer {
    #[account(mut)]
    pub writer: Signer,
    #[account(
        mut,
        owner = crate::ID @ ProgramError::InvalidArgument,
        seeds = [SIGNATURE_BUFFER_SEED, writer.address().as_ref()],
        bump
    )]
    pub buffer: UncheckedAccount,
}

pub fn close_signature_buffer(ctx: &mut Context<CloseSignatureBuffer>) -> Result<()> {
    let mut writer = *ctx.accounts.writer.account();
    let mut buffer = *ctx.accounts.buffer.account();
    let refund = writer.lamports().checked_add(buffer.lamports()).ok_or(ProgramError::ArithmeticOverflow)?;
    writer.set_lamports(refund);

    buffer.close()
}
