use anchor_lang::prelude::*;
use intents_builder::account::is_uninitialized;

use crate::error::RegistryError;
use crate::state::buffer::{BufferAccount, BufferV1, MAX_DOCUMENT_LEN};
use crate::state::tail::create_with_tail;
use crate::state::{MaybeCreated, BUFFER_SEED};

/// The first write creates the buffer at the size of the whole document, and the writer pays its
/// rent. Each later write must come from the same writer and name the same length. The handler
/// checks both, because the first write creates the account that it checks.
#[derive(Accounts)]
// Anchor's exit hook binds the argument and does not read it. The underscore keeps that from a
// warning.
#[instruction(_buffer_id: u32)]
pub struct WriteBuffer {
    #[account(mut)]
    pub writer: Signer,
    #[account(mut, seeds = [BUFFER_SEED, writer.address().as_ref(), &_buffer_id.to_le_bytes()], bump)]
    pub buffer: MaybeCreated<BufferAccount>,
    pub system_program: Program<System>,
}

/// Where a part goes in the document, and its bytes.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct WriteBufferArgs<'a> {
    pub buffer_id: u32,
    pub document_len: u16,
    pub offset: u16,
    pub bytes: &'a [u8],
}

impl WriteBufferArgs<'_> {
    pub fn check_document_len(&self) -> Result<()> {
        require!(usize::from(self.document_len) <= MAX_DOCUMENT_LEN, RegistryError::DocumentTooLarge);

        Ok(())
    }
}

pub fn write_buffer(ctx: &mut Context<WriteBuffer>, args: WriteBufferArgs<'_>) -> Result<()> {
    let WriteBuffer { writer, buffer, .. } = &ctx.accounts;
    let document_len = usize::from(args.document_len);
    let buffer_id = args.buffer_id.to_le_bytes();
    let seeds: [&[u8]; 4] = [BUFFER_SEED, writer.address().as_ref(), &buffer_id, &[ctx.bumps.buffer]];

    let mut buffer = match is_uninitialized(buffer) {
        true => {
            let header = BufferV1 { authority: *writer.address() };

            create_with_tail(buffer, writer, header, document_len, &seeds)?
        }
        false => BufferAccount::load_mut(**buffer)?,
    };
    require!(buffer.authority == *writer.address() && buffer.len() == document_len, RegistryError::WrongBuffer);

    let start = usize::from(args.offset);
    let end = start.checked_add(args.bytes.len()).ok_or(ProgramError::ArithmeticOverflow)?;
    buffer.as_mut_slice().get_mut(start..end).ok_or(RegistryError::OutOfBuffer)?.copy_from_slice(args.bytes);

    Ok(())
}
