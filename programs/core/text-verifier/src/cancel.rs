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
use intents_vector_text::calls::CallsKind;
use intents_vector_text::shape::Shape;
use intents_vector_text::transaction::Transaction;
use intents_vector_text::wallet::Wallet;
use intents_vector_text::{vector_cancel_message, VectorTextError};

use crate::account::NonceOrVector;
use crate::instructions::VerifyAccounts;
use crate::intent::{effective_nonce, passed_calls};
use crate::owner::OwnerSignature;
use crate::registry::RegistryCheck;
use crate::state::Leading;
use crate::{SignatureScheme, VerifierProgram};

pub fn verify<P: VerifierProgram>(
    verify: &VerifyAccounts<'_, P>,
    transaction: &Transaction<'_>,
    relay_text: Option<&[u8]>,
    owner: OwnerSignature<'_>,
) -> Result<()> {
    let Leading { accounts, remaining } = Leading::<P::NonceAccounts>::read(&P::ID, verify.remaining)?;
    let nonce_or_vector = accounts.as_ref();
    let remaining = owner.accounts_after_buffer(remaining)?;
    let vector = verify.vector;
    let wallet = Wallet::read(vector.address(), &vector.data()?, &P::DEPLOYMENT, P::Scheme::KEY_LEN)?;

    let relay_line = match relay_text {
        Some(text) => {
            relay(transaction, &wallet, nonce_or_vector, remaining, text)?;
            Some(core::str::from_utf8(text).map_err(|_| ProgramError::InvalidInstructionData)?)
        }
        None => {
            Shape::check_cancel(transaction, &P::DEPLOYMENT, vector.address(), nonce_or_vector.address())
                .map_err(|_| VectorTextError::CancelNotAlone)?;
            require!(remaining.is_empty(), VectorTextError::CancelArguments);

            None
        }
    };

    let lane = (nonce_or_vector.address() != vector.address()).then_some(nonce_or_vector);
    let nonce = effective_nonce(&wallet, lane)?;
    let lane_address = lane.map(|view| SpecAddress(view.address().to_bytes()));
    let cancel = vector_cancel_message(P::CLUSTER, lane_address.as_ref(), &nonce, relay_line);

    owner.check(vector, &[cancel.as_bytes()]).map_err(|_| VectorTextError::CancelSignature.into())
}

/// Checks the `execute` with no steps that pays the relay fee, and the registry's relay line.
fn relay<P: VerifierProgram>(
    transaction: &Transaction<'_>,
    wallet: &Wallet,
    nonce_or_vector: &NonceOrVector<P>,
    accounts: &[AccountView],
    relay_text: &[u8],
) -> Result<()> {
    let Leading { remaining: tail, .. } = Leading::<P::RegistryAccounts>::read(&P::ID, accounts)?;
    let shape = Shape::check(transaction, &P::DEPLOYMENT, wallet.address(), nonce_or_vector.address())
        .map_err(|_| VectorTextError::CancelNotAlone)?;
    let calls = passed_calls(&shape, wallet, tail)?;
    require!(calls.kind == CallsKind::Execute, VectorTextError::CancelNotAlone);

    RegistryCheck { tail, principal: wallet.system(), calls: &calls.indexed, text: relay_text }
        .render(BundleForm::FeeOnly)
}
