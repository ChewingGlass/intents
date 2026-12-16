use anchor_lang::prelude::*;
use intents_vector_text::args::{Request, VerifyData};
use intents_vector_text::signature::HeldSignature;
use intents_vector_text::transaction::Transaction;

use super::own_data;
use crate::{cancel, intent, SignatureScheme, VerifierProgram};

/// The accounts of Vector's `Verify` that the handler reads.
pub struct VerifyAccounts<'a> {
    pub vector: &'a AccountView,
    pub instructions: &'a AccountView,
}

/// The accounts struct of `Verify`. `program!` stamps it, because it checks the owner of the Vector
/// account against the cluster's Vector program.
pub trait VerifyAccountsStruct: Bumps {
    fn verify_accounts(&self) -> VerifyAccounts<'_>;
}

/// The number of accounts of `Verify`: the Vector account, the message and the instructions sysvar.
pub const VERIFY_ACCOUNTS_LEN: usize = 3;

/// Vector's `Verify`: the owner signed the text of this transaction at the wallet's nonce. The
/// `Advance` right after it moves the nonce. An empty invocation marks a cancel, which moves the
/// nonce and runs nothing. The pause and `intent::IntentAccounts`, or `cancel::CancelAccounts`,
/// follow the accounts of `Verify`.
pub fn verify<P: VerifierProgram, A: VerifyAccountsStruct>(ctx: &mut Context<A>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let accounts = ctx.accounts.verify_accounts();
    let sysvar = accounts.instructions.try_borrow()?;
    let transaction = Transaction::read(&sysvar)?;
    let data = own_data(&transaction, &P::ID, 0)?;
    let data = VerifyData::read(data)?;
    let held = held_signature::<P>(&data, &remaining);

    match data.args(held.inline_len())?.request()? {
        Request::Intent(args) => intent::verify::<P>(&accounts, &remaining, &transaction, args, held),
        Request::Cancel(args) => cancel::verify::<P>(&accounts, &remaining, &transaction, args, held),
    }
}

/// The request names a signature buffer when it passes an account of this verifier of the
/// signature's length in the buffer slot.
fn held_signature<P: VerifierProgram>(data: &VerifyData<'_>, remaining: &[AccountView]) -> HeldSignature {
    let signature = P::Scheme::SIGNATURE;
    let Some(slot) = signature.buffer_slot(data) else { return signature.held(false) };
    let buffered = slot
        .index
        .checked_sub(VERIFY_ACCOUNTS_LEN)
        .and_then(|index| remaining.get(index))
        .is_some_and(|view| view.owned_by(&P::ID) && view.data_len() == slot.size);

    signature.held(buffered)
}
