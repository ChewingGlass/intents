use anchor_lang::prelude::*;
use intents_vector_text::args::{Request, VerifyData};
use intents_vector_text::transaction::Transaction;

use super::own_data;
use crate::account::{SignatureBuffer, VectorAccount};
use crate::owner::OwnerSignature;
use crate::{cancel, intent, SignatureScheme, VerifierProgram};

/// The accounts of Vector's `Verify` that the handler reads, and the accounts after them.
pub struct VerifyAccounts<'a, P> {
    pub vector: &'a VectorAccount<P>,
    pub instructions: &'a Sysvar<SysvarInstructions>,
    pub remaining: &'a [AccountView],
}

/// The number of accounts of `Verify`: the Vector account, the message and the instructions sysvar.
pub const VERIFY_ACCOUNTS_LEN: usize = 3;

/// Vector's `Verify`: the owner signed the text of this transaction at the wallet's nonce. The
/// `Advance` right after it moves the nonce. The head of the data names the request. An intent
/// runs the `Passthrough` after the `Advance`, and a registry check renders its text. A cancel moves
/// the nonce, and a relayed cancel also pays the relay fee.
///
/// An intent adds `RegistryAccounts`, `NonceAccounts`, the signature buffer if it names one, and the
/// tail. A cancel adds `NonceAccounts` and the buffer. A relayed cancel then adds `RegistryAccounts`
/// and the tail.
pub fn verify<P: VerifierProgram>(accounts: &VerifyAccounts<'_, P>) -> Result<()> {
    #[allow(clippy::disallowed_methods, reason = "`Sysvar` proves the account, and gives no access to its bytes")]
    let sysvar = accounts.instructions.account().try_borrow()?;
    let transaction = Transaction::read(&sysvar)?;
    let data = VerifyData::read(own_data(&transaction, &P::ID, 0)?)?;
    let buffer = signature_buffer::<P>(&data, accounts.remaining);
    let args = data.args(P::Scheme::SIGNATURE.held(buffer.is_some()).inline_len())?;
    let owner = OwnerSignature { envelope: args.envelope, signature: args.signature, buffer };

    match args.request {
        Request::Intent(request) => intent::verify(accounts, &transaction, request, owner),
        Request::Cancel { relay_text } => cancel::verify(accounts, &transaction, relay_text, owner),
    }
}

/// The request names a signature buffer when it passes an account of this verifier of the
/// signature's length in the buffer slot.
fn signature_buffer<'a, P: VerifierProgram>(
    data: &VerifyData<'_>,
    remaining: &'a [AccountView],
) -> Option<SignatureBuffer<'a>> {
    let slot = P::Scheme::SIGNATURE.buffer_slot(data)?;
    let account = remaining.get(slot.index.checked_sub(VERIFY_ACCOUNTS_LEN)?)?;

    SignatureBuffer::load::<P>(account, slot.size)
}
