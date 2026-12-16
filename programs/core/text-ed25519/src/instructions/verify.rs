use anchor_lang::prelude::*;
use intents_vector_text::args::{Request, VerifyArgs};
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
    let held = scheme::SIGNATURE.held(false);

    match VerifyArgs::read(data, held.inline_len())?.request()? {
        Request::Intent(args) => intent::verify(&ctx.accounts, &remaining, &transaction, args),
        Request::Cancel(args) => cancel::verify(&ctx.accounts, &remaining, &transaction, args),
    }
}
