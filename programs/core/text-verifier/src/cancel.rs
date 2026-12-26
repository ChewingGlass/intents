//! `Verify` of a cancel. A cancel moves one nonce of a wallet. Each lane's text hashes the main
//! nonce, so a cancel of the main nonce stops every unsent text. A cancel of a lane stops only that
//! lane's texts. An unpaid cancel reads neither the registry nor the pause: it moves no funds, and an
//! owner must be able to stop signed texts during an incident.
//!
//! A relayed cancel also pays the relay fee, through an `execute` with no steps in the `Passthrough`
//! after the `Advance`. `check_render` renders its relay line, so it runs only while the verifier
//! runs, and the registry counts the fee against the wallet's guards.

use anchor_lang::prelude::*;
use intents_spec::registry::checks::BundleForm;
use intents_spec::Address as SpecAddress;
use intents_vector_text::calls::PassedCalls;
use intents_vector_text::shape::Shape;
use intents_vector_text::transaction::Transaction;
use intents_vector_text::wallet::Wallet;
use intents_vector_text::{vector_cancel_message, VectorTextError};

use crate::account::{wallet, NonceOrVector};
use crate::instructions::VerifyAccounts;
use crate::intent::{effective_nonce, passed_calls};
use crate::owner::OwnerSignature;
use crate::registry::{registry_tail, RegistryCheck};
use crate::VerifierProgram;

pub fn verify<P: VerifierProgram>(
    verify: &VerifyAccounts<'_, P>,
    transaction: &Transaction<'_>,
    relayed: bool,
    owner: OwnerSignature<'_>,
) -> Result<()> {
    let VerifyAccounts { vector, nonce_or_vector, remaining, .. } = *verify;
    let wallet = wallet(vector)?;

    let (has_lane, relay_text) = match relayed {
        true => {
            let (shape, text) = relay(transaction, &wallet, nonce_or_vector, remaining)?;

            (shape.has_lane(), Some(text))
        }
        false => {
            let shape = Shape::check_cancel(transaction, &P::DEPLOYMENT, vector.address(), nonce_or_vector.address())
                .map_err(|_| VectorTextError::CancelNotAlone)?;
            require!(remaining.is_empty(), VectorTextError::CancelArguments);

            (shape.has_lane(), None)
        }
    };

    let relay_line = relay_text
        .as_deref()
        .map(core::str::from_utf8)
        .transpose()
        .map_err(|_| ProgramError::InvalidInstructionData)?;

    let lane = has_lane.then_some(nonce_or_vector);
    let nonce = effective_nonce(&wallet, lane)?;
    let lane_address = lane.map(|view| SpecAddress(view.address().to_bytes()));
    let cancel = vector_cancel_message(P::CLUSTER, lane_address.as_ref(), &nonce, relay_line);

    owner.check(vector, [cancel.as_bytes(), &[]]).map_err(cancel_signature)
}

/// A signature that does not cover the cancel text is `CancelSignature`. Any other error passes on.
fn cancel_signature(error: ProgramError) -> ProgramError {
    match error == VectorTextError::WrongSignature.into() {
        true => VectorTextError::CancelSignature.into(),
        false => error,
    }
}

/// Checks the `execute` with no steps that pays the relay fee. Answers the shape of the transaction
/// and the registry's relay line.
fn relay<'a, P: VerifierProgram>(
    transaction: &Transaction<'a>,
    wallet: &Wallet,
    nonce_or_vector: &NonceOrVector<P>,
    accounts: &[AccountView],
) -> Result<(Shape<'a>, Vec<u8>)> {
    let tail = registry_tail::<P>(accounts)?;
    let shape = Shape::check(transaction, &P::DEPLOYMENT, wallet.address(), nonce_or_vector.address())
        .map_err(|_| VectorTextError::CancelNotAlone)?;
    let check = RegistryCheck { tail, principal: wallet.system() };
    let text = match passed_calls(&shape, wallet, tail)? {
        PassedCalls::Execute(call) => check.render(call.indexed(), BundleForm::FeeOnly)?,
        PassedCalls::NotOneExecute { indexed } => check.render(&indexed, BundleForm::FeeOnly)?,
        PassedCalls::Direct { .. } => return Err(VectorTextError::CancelNotAlone.into()),
    };

    Ok((shape, text))
}
