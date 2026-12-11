use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{signature_buffer_len, SignatureBufferHeaderV1, SIGNATURE_BUFFER_SEED};
use sdp_intents_owner_schemes::OwnerKind;
use sdp_intents_spec::Address as SpecAddress;

use crate::owner_signature::OwnerSignatureArgs;
use crate::state::{Bunker, BUNKER_SEED};
use crate::BunkerError;

/// Writes the owner's signature of an `execute`, or a new owner's signature of an `accept_owner`, to
/// the writer's buffer for the bunker, before the call (`crate::signature_source`). The seeds name
/// the writer, so no other account can create or change the buffer. A second write replaces the
/// signature, so a buffer that a call did not read never blocks the writer. The buffer takes a
/// signature of any kind, because a new owner's kind can differ from the bunker's. The call that
/// reads it checks the kind.
#[derive(Accounts)]
pub struct WriteSignatureBuffer {
    #[account(mut)]
    pub writer: Signer,
    #[account(seeds = [BUNKER_SEED, bunker.create_key.as_ref()], bump = bunker.bump,
        constraint = bunker.is_current() @ BunkerError::WrongVersion)]
    pub bunker: Bunker,
    #[account(mut, seeds = [SIGNATURE_BUFFER_SEED, bunker.address().as_ref(), writer.address().as_ref()], bump,
        constraint = signature_buffer.owned_by(&crate::ID)
            || signature_buffer.owned_by(&anchor_lang::system_program::ID) @ BunkerError::WrongSignatureBuffer)]
    pub signature_buffer: UncheckedAccount,
    pub system_program: Program<System>,
}

impl WriteSignatureBuffer {
    pub fn handler(ctx: &mut Context<Self>, signature: &OwnerSignatureArgs<'_>) -> Result<()> {
        let accounts = &ctx.accounts;
        let kind = OwnerKind::try_from(signature.kind).map_err(|_| BunkerError::UnknownOwnerKind)?;
        require!(signature.bytes.len() == kind.signature_len(), BunkerError::BadData);

        let bunker = accounts.bunker.address();
        let writer = accounts.writer.address();
        let seeds: [&[u8]; 4] =
            [SIGNATURE_BUFFER_SEED, bunker.as_ref(), writer.as_ref(), &[ctx.bumps.signature_buffer]];
        let mut buffer = *accounts.signature_buffer.account();
        if !buffer.owned_by(&crate::ID) {
            let space = signature_buffer_len(kind);
            anchor_lang::create_account_signed(accounts.writer.account(), &buffer, space, &crate::ID, &seeds)?;
        }

        let header =
            SignatureBufferHeaderV1::new(kind, &SpecAddress(bunker.to_bytes()), &SpecAddress(writer.to_bytes()));
        let mut data = buffer.try_borrow_mut()?;
        require!(data.len() == signature_buffer_len(kind), BunkerError::WrongSignatureBuffer);
        let (written, bytes) =
            data.split_first_chunk_mut::<{ SignatureBufferHeaderV1::LEN }>().ok_or(BunkerError::BadData)?;
        *written = header.to_bytes();
        bytes.copy_from_slice(signature.bytes);

        Ok(())
    }
}

/// Closes the writer's buffer for the bunker and returns its rent to the writer, such as after an
/// execute that did not land.
#[derive(Accounts)]
pub struct CloseSignatureBuffer {
    #[account(mut)]
    pub writer: Signer,
    pub bunker: UncheckedAccount,
    #[account(mut, seeds = [SIGNATURE_BUFFER_SEED, bunker.address().as_ref(), writer.address().as_ref()], bump,
        owner = crate::ID @ BunkerError::WrongSignatureBuffer)]
    pub signature_buffer: UncheckedAccount,
}

impl CloseSignatureBuffer {
    pub fn handler(ctx: &mut Context<Self>) -> Result<()> {
        crate::signature_source::close(ctx.accounts.signature_buffer.account(), ctx.accounts.writer.account())
    }
}
