use anchor_lang::prelude::*;
use intents_vector_text::signature::SIGNATURE_BUFFER_SEED;

use super::SignatureBuffer;

/// Only the writer changes its buffer.
#[derive(Accounts)]
pub struct WriteSignatureBuffer {
    pub writer: Signer,
    #[account(mut, seeds = [SIGNATURE_BUFFER_SEED, writer.address().as_ref()], bump)]
    pub buffer: Account<SignatureBuffer>,
}

/// A part of the signature and where it goes.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct WriteSignatureBufferArgs<'a> {
    pub offset: u16,
    pub part: &'a [u8],
}

pub fn write_signature_buffer(
    ctx: &mut Context<WriteSignatureBuffer>,
    args: WriteSignatureBufferArgs<'_>,
) -> Result<()> {
    let start = usize::from(args.offset);
    let end = start.checked_add(args.part.len()).ok_or(ProgramError::ArithmeticOverflow)?;
    let SignatureBuffer(signature) = &mut *ctx.accounts.buffer;
    signature.get_mut(start..end).ok_or(ProgramError::InvalidInstructionData)?.copy_from_slice(args.part);

    Ok(())
}
