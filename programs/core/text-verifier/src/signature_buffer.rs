//! The signature buffer: a PDA of the verifier, one for each writer, that holds the owner's signature
//! for a transaction that cannot. A scheme takes one when its `SignatureLocation` is
//! `InlineOrBuffer`, and its program then calls `program!` with `signature_buffer`.

use anchor_lang::prelude::*;
use pinocchio::account::Ref;

use crate::VerifierProgram;

pub const SIGNATURE_BUFFER_SEED: &[u8] = b"signature";

/// A part of the signature and where it goes.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct WriteSignatureBufferArgs<'a> {
    pub offset: u16,
    pub part: &'a [u8],
}

impl WriteSignatureBufferArgs<'_> {
    pub fn write_into(&self, signature: &mut [u8]) -> Result<()> {
        let start = usize::from(self.offset);
        let end = start.checked_add(self.part.len()).ok_or(ProgramError::ArithmeticOverflow)?;
        signature.get_mut(start..end).ok_or(ProgramError::InvalidInstructionData)?.copy_from_slice(self.part);

        Ok(())
    }
}

/// A signature buffer of the verifier, as `Verify` reads it from the remaining accounts.
#[derive(Clone, Copy)]
pub struct SignatureBufferView<'a>(&'a AccountView);

impl<'a> SignatureBufferView<'a> {
    /// `account` as a buffer of `len` bytes. Only the verifier can change a buffer, and the runtime
    /// refuses a CPI back to the verifier, so the proof holds after the registry CPI.
    pub fn load<P: VerifierProgram>(account: &'a AccountView, len: usize) -> Option<Self> {
        // allow-account-check: this is the typed loader of a remaining account
        (account.owned_by(&P::ID) && account.data_len() == len).then_some(Self(account))
    }

    #[allow(clippy::disallowed_methods, reason = "`load` is the only constructor, and it checks the owner")]
    pub fn signature(&self) -> Result<Ref<'a, [u8]>> {
        self.0.try_borrow()
    }
}
