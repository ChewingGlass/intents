use anchor_lang::prelude::*;
use intents_owner_schemes::offchain::SignedForm;
use intents_vector_text::args::{Request, VerifyData};
use intents_vector_text::transaction::Transaction;

use super::own_data;
use crate::account::{NonceOrVector, VectorAccount};
use crate::owner::{HeldSignature, OwnerSignature};
use crate::signature_buffer::SignatureBufferView;
use crate::{cancel, intent, SignatureScheme, VerifierProgram};

/// The accounts of Vector's `Verify` that the handler reads, and the accounts after them.
pub struct VerifyAccounts<'a, P> {
    pub vector: &'a VectorAccount<P>,
    pub instructions: &'a Sysvar<SysvarInstructions>,
    pub nonce_or_vector: &'a NonceOrVector<P>,
    pub remaining: &'a [AccountView],
}

/// Vector's `Verify`: the owner signed the text of this transaction at the wallet's nonce. The
/// `Advance` right after it moves the nonce. The head of the data names the request. An intent
/// runs the `Passthrough` after the `Advance`, and a registry check renders its text. A cancel moves
/// the nonce, and a relayed cancel also pays the relay fee.
///
/// The remaining accounts are the signature buffer if the request names one, then
/// `RegistryAccounts` and the tail. An unpaid cancel adds only the buffer.
pub fn verify<P: VerifierProgram>(accounts: &VerifyAccounts<'_, P>) -> Result<()> {
    #[allow(clippy::disallowed_methods, reason = "`Sysvar` proves the account, and gives no access to its bytes")]
    let sysvar = accounts.instructions.account().try_borrow()?;
    let transaction = Transaction::read(&sysvar)?;
    let data = VerifyData::read(own_data(&transaction, &P::ID, 0)?)?;

    let buffer = P::Scheme::SIGNATURE.buffer_len().zip(accounts.remaining.first());
    let buffer = buffer.and_then(|(len, account)| SignatureBufferView::load::<P>(account, len));
    let remaining = accounts.remaining.get(usize::from(buffer.is_some())..).unwrap_or_default();
    let accounts = VerifyAccounts { remaining, ..*accounts };

    let inline_len = match buffer {
        Some(_) => 0,
        None => P::Scheme::SIGNATURE.signature_len(),
    };

    let args = data.args(inline_len)?;
    let form = SignedForm::parse(args.envelope).map_err(|_| ProgramError::InvalidInstructionData)?;
    let signature = buffer.map_or(HeldSignature::Inline(args.signature), HeldSignature::Buffer);
    let owner = OwnerSignature { form, signature };

    match args.request {
        Request::Intent(request) => intent::verify(&accounts, &transaction, request, owner),
        Request::Cancel { relay_text } => cancel::verify(&accounts, &transaction, relay_text, owner),
    }
}
