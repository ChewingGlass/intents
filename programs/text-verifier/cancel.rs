//! `Verify` of a cancel. `intents_vector_text::cancel` gives the rules.

use anchor_lang::prelude::*;
use intents_spec::Address as SpecAddress;
use intents_vector_text::args::CancelArgs;
use intents_vector_text::cancel::{require_editable_unguarded_scope, CancelTransfer};
use intents_vector_text::shape::Shape;
use intents_vector_text::signature::HeldSignature;
use intents_vector_text::transaction::Transaction;
use intents_vector_text::wallet::{Identity, Wallet};
use intents_vector_text::{vector_cancel_message, RelayFee, VectorTextError, REGISTRY};

use crate::verifier::instructions::Verify;
use crate::verifier::intent::effective_nonce;
use crate::verifier::owner::{OwnerSignature, SignatureInputs};
use crate::verifier::state::{PauseV1, PAUSE_SEED};
use crate::verifier::{deployment, SignatureScheme, CLUSTER};

/// The accounts of a cancel after those of `Verify`. A relayed cancel adds `RelayAccounts`.
#[derive(Accounts)]
pub struct CancelAccounts {
    /// The Vector account itself, or the nonce account of a lane, as `Advance` lists it.
    pub nonce_or_vector: UncheckedAccount,
}

/// The accounts that a relayed cancel adds. It pays from the vault, so it runs only while the
/// verifier runs, and only under the wallet's own scope.
#[derive(Accounts)]
#[allow(dead_code, reason = "only the constraints read these accounts")]
pub struct RelayAccounts {
    #[account(seeds = [PAUSE_SEED], bump, constraint = pause.running()? @ VectorTextError::Paused)]
    pub pause: Account<PauseV1>,
    #[account(owner = REGISTRY @ VectorTextError::CancelRelayScope)]
    pub scope: UncheckedAccount,
}

pub fn verify<S: SignatureScheme>(
    verify: &Verify,
    remaining: &[AccountView],
    transaction: &Transaction<'_>,
    args: CancelArgs<'_>,
    held: HeldSignature,
) -> Result<()> {
    let (accounts, _, ()) = CancelAccounts::try_accounts(&crate::ID, remaining, &[])?;
    let remaining = remaining.get(CancelAccounts::HEADER_SIZE..).ok_or(ProgramError::NotEnoughAccountKeys)?;
    let inputs = SignatureInputs::read(held, remaining)?;
    let deployment = deployment();
    let vector = verify.vector.account();
    let nonce_or_vector = accounts.nonce_or_vector.account();
    let paid = Shape::check_cancel(transaction, &deployment, vector.address(), nonce_or_vector.address())?;

    let data = vector.try_borrow()?;
    let wallet = Wallet::read(vector.address(), &data, &deployment, S::KEY_LEN)?;
    let relay = match paid {
        Some(shape) => Some(relay_fee(&wallet, &shape, inputs.remaining)?),
        None if inputs.remaining.is_empty() => None,
        None => return Err(VectorTextError::CancelArguments.into()),
    };

    let lane = (nonce_or_vector.address() != vector.address()).then_some(nonce_or_vector);
    let nonce = effective_nonce(&wallet, lane)?;
    let lane_address = lane.map(|view| SpecAddress(view.address().to_bytes()));
    let cancel = vector_cancel_message(CLUSTER, lane_address.as_ref(), &nonce, relay.as_ref());

    let signature = OwnerSignature { envelope: args.envelope, signature: args.signature, buffer: inputs.buffer };
    let identity = Identity::read(&data, S::KEY_LEN)?;
    signature.check_identity::<S>(&identity, &[cancel.as_bytes()]).map_err(|_| VectorTextError::CancelSignature.into())
}

/// The fee that the `Passthrough` after `Advance` pays. It holds one System transfer from the vault
/// to a signer of the transaction, and nothing else.
fn relay_fee(wallet: &Wallet, shape: &Shape<'_>, accounts: &[AccountView]) -> Result<RelayFee> {
    let transfer = CancelTransfer::read(shape)?;
    require!(accounts.len() == RelayAccounts::HEADER_SIZE, VectorTextError::CancelArguments);

    let (relay, _, ()) = RelayAccounts::try_accounts(&crate::ID, accounts, &[])?;
    require!(wallet.has_own_scope() && relay.scope.address() == &wallet.scope()?, VectorTextError::CancelRelayScope);
    require_editable_unguarded_scope(&relay.scope.try_borrow()?)?;

    transfer.fee(shape, wallet)
}
