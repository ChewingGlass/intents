use anchor_lang::prelude::*;
use intents_vector_text::args::{Request, VerifyArgs};
use intents_vector_text::signature::HeldSignature;
use intents_vector_text::transaction::{Transaction, INSTRUCTIONS_SYSVAR};

use super::own_data;
use crate::{cancel, intent, scheme, VECTOR_PROGRAM};

/// Vector's `Verify`: the owner signed the text of this transaction at the wallet's nonce. The
/// `Advance` right after it moves the nonce. An empty invocation marks a cancel, which moves the
/// nonce and runs nothing. `intent::IntentAccounts` and `cancel::CancelAccounts` follow these.
#[derive(Accounts)]
pub struct Verify {
    #[account(owner = VECTOR_PROGRAM @ ProgramError::InvalidAccountOwner)]
    pub vector: UncheckedAccount,
    /// The message that the transaction signs, an address with no account. `Advance` checks it.
    pub message: UncheckedAccount,
    #[account(address = INSTRUCTIONS_SYSVAR @ ProgramError::UnsupportedSysvar)]
    pub instructions: UncheckedAccount,
}

pub fn verify(ctx: &mut Context<Verify>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let sysvar = ctx.accounts.instructions.try_borrow()?;
    let transaction = Transaction::read(&sysvar)?;
    let data = own_data(&transaction, 0)?;
    let held = held_signature(data, &remaining)?;

    match VerifyArgs::read(data, held.inline_len())?.request()? {
        Request::Intent(args) => intent::verify(&ctx.accounts, &remaining, &transaction, args, held),
        Request::Cancel(args) => cancel::verify(&ctx.accounts, &remaining, &transaction, args, held),
    }
}

/// The request names a signature buffer when it passes an account of this verifier of the
/// signature's length in the buffer slot.
fn held_signature(data: &[u8], remaining: &[AccountView]) -> Result<HeldSignature> {
    let Some(slot) = scheme::SIGNATURE.buffer_slot(data)? else { return Ok(scheme::SIGNATURE.held(false)) };
    let index = slot.index.checked_sub(<Verify as TryAccounts>::HEADER_SIZE).ok_or(ProgramError::InvalidArgument)?;
    let buffered = remaining.get(index).is_some_and(|view| view.owned_by(&crate::ID) && view.data_len() == slot.size);

    Ok(scheme::SIGNATURE.held(buffered))
}
