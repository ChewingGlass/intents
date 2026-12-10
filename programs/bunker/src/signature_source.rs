//! The owner's signature of an `execute`, from its args or from a signature buffer
//! (`sdp_intents_bunker_text::SignatureBuffer`). A large execute and an ML-DSA-44 signature do not
//! fit one 4,096-byte transaction, so the writer puts the signature in a buffer first.
//!
//! A buffer gives no account new power. It holds a signature that its writer already holds, only
//! its writer can use it or close it, and the bunker verifies it as a signature in the args. Every
//! part of this path is in this module and in `instructions/signature_buffer.rs`.

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::SignatureBuffer;

use crate::owner_signature::OwnerSignatureArgs;
use crate::BunkerError;

/// Where an `execute` takes the owner's signature. The execute names a signature buffer only with
/// `Buffer`, and the buffer's writer pays its `begin_inner_intent`.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub enum OwnerSignatureSource<'a> {
    Args(OwnerSignatureArgs<'a>),
    Buffer,
}

/// The owner's signature from the args, or from `buffer`, the data of the execute's signature
/// buffer. A buffer must be one that `writer`, which signs, wrote for `bunker`.
pub(crate) fn owner_signature<'a>(
    source: &'a OwnerSignatureSource<'_>,
    buffer: Option<&'a [u8]>,
    bunker: &Address,
    writer: Option<&AccountView>,
) -> Result<OwnerSignatureArgs<'a>> {
    match (source, buffer) {
        (OwnerSignatureSource::Args(signature), None) => {
            Ok(OwnerSignatureArgs { kind: signature.kind, bytes: signature.bytes })
        }
        (OwnerSignatureSource::Buffer, Some(data)) => {
            let read = SignatureBuffer::parse(data).map_err(|_| BunkerError::WrongSignatureBuffer)?;
            let written_by = |writer: &AccountView| writer.is_signer() && read.writer.0 == writer.address().to_bytes();
            require!(read.bunker.0 == bunker.to_bytes(), BunkerError::WrongSignatureBuffer);
            require!(writer.is_some_and(written_by), BunkerError::WrongSignatureBuffer);

            Ok(OwnerSignatureArgs { kind: read.signature.kind(), bytes: read.signature.bytes() })
        }
        (OwnerSignatureSource::Args(_), Some(_)) | (OwnerSignatureSource::Buffer, None) => {
            Err(BunkerError::WrongSignatureBuffer.into())
        }
    }
}

/// Moves every lamport of the buffer to its writer, then closes it.
pub(crate) fn close(buffer: &AccountView, writer: &AccountView) -> Result<()> {
    let (mut buffer, mut writer) = (*buffer, *writer);
    require!(buffer.address() != writer.address(), BunkerError::WrongSignatureBuffer);

    let lamports = writer.lamports().checked_add(buffer.lamports()).ok_or(ProgramError::ArithmeticOverflow)?;
    writer.set_lamports(lamports);
    buffer.set_lamports(0);

    buffer.close()
}
