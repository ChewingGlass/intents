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
use intents_vector_text::{vector_cancel_message, VectorTextError, REGISTRY};

use crate::instructions::VerifyAccounts;
use crate::intent::{effective_nonce, passed_calls};
use crate::owner::SignedRequest;
use crate::registry::RegistryCheck;
use crate::state::AfterPause;
use crate::{SignatureScheme, VerifierProgram, NO_PROGRAM};

/// The accounts of a cancel after those of `Verify`. The signature buffer, if the request names one,
/// follows. A relayed cancel then adds the pause, `RelayAccounts` and the tail.
#[derive(Accounts)]
#[accounts_program_id(NO_PROGRAM)]
pub struct CancelAccounts {
    /// The Vector account itself, or the nonce account of a lane, as `Advance` lists it.
    pub nonce_or_vector: UncheckedAccount,
}

/// The accounts that a relayed cancel adds after the pause.
#[derive(Accounts)]
#[accounts_program_id(NO_PROGRAM)]
#[allow(dead_code, reason = "only the constraints read the registry")]
pub struct RelayAccounts {
    #[account(
        address = REGISTRY @ ProgramError::IncorrectProgramId,
        constraint = registry.executable() @ ProgramError::IncorrectProgramId
    )]
    pub registry: UncheckedAccount,
}

pub fn verify<P: VerifierProgram>(
    verify: &VerifyAccounts<'_>,
    remaining: &[AccountView],
    transaction: &Transaction<'_>,
    relay_text: Option<&[u8]>,
    signed: SignedRequest<'_>,
) -> Result<()> {
    let (accounts, _, ()) = CancelAccounts::try_accounts(&P::ID, remaining, &[])?;
    let remaining = remaining.get(CancelAccounts::HEADER_SIZE..).ok_or(ProgramError::NotEnoughAccountKeys)?;
    let inputs = signed.read_buffer(remaining)?;
    let vector = verify.vector;
    let nonce_or_vector = accounts.nonce_or_vector.account();
    let wallet = Wallet::read(vector.address(), &vector.try_borrow()?, &P::DEPLOYMENT, P::Scheme::KEY_LEN)?;

    let relay_line = match relay_text {
        Some(text) => {
            relay::<P>(transaction, &wallet, nonce_or_vector, inputs.remaining, text)?;
            Some(core::str::from_utf8(text).map_err(|_| ProgramError::InvalidInstructionData)?)
        }
        None => {
            Shape::check_cancel(transaction, &P::DEPLOYMENT, vector.address(), nonce_or_vector.address())
                .map_err(|_| VectorTextError::CancelNotAlone)?;
            require!(inputs.remaining.is_empty(), VectorTextError::CancelArguments);

            None
        }
    };

    let lane = (nonce_or_vector.address() != vector.address()).then_some(nonce_or_vector);
    let nonce = effective_nonce::<P>(&wallet, lane)?;
    let lane_address = lane.map(|view| SpecAddress(view.address().to_bytes()));
    let cancel = vector_cancel_message(P::CLUSTER, lane_address.as_ref(), &nonce, relay_line);

    inputs.owner.check::<P>(vector, &[cancel.as_bytes()]).map_err(|_| VectorTextError::CancelSignature.into())
}

/// Checks the `execute` with no steps that pays the relay fee, and the registry's relay line.
fn relay<P: VerifierProgram>(
    transaction: &Transaction<'_>,
    wallet: &Wallet,
    nonce_or_vector: &AccountView,
    accounts: &[AccountView],
    relay_text: &[u8],
) -> Result<()> {
    let AfterPause { remaining: tail, .. } = AfterPause::<RelayAccounts>::read::<P>(accounts)?;
    let shape = Shape::check(transaction, &P::DEPLOYMENT, wallet.address(), nonce_or_vector.address())
        .map_err(|_| VectorTextError::CancelNotAlone)?;
    let calls = passed_calls(&shape, wallet, tail)?;
    require!(calls.kind == CallsKind::Execute, VectorTextError::CancelNotAlone);

    RegistryCheck { tail, principal: wallet.system(), calls: &calls.indexed, text: relay_text }
        .render(BundleForm::FeeOnly)
}
