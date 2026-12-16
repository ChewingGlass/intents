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

use crate::instructions::VerifyAccounts;
use crate::intent::effective_nonce;
use crate::owner::{OwnerSignature, SignatureInputs};
use crate::state::AfterPause;
use crate::{SignatureScheme, VerifierProgram, NO_PROGRAM};

/// The accounts of a cancel after those of `Verify`. A relayed cancel adds the pause and
/// `RelayAccounts`.
#[derive(Accounts)]
#[accounts_program_id(NO_PROGRAM)]
pub struct CancelAccounts {
    /// The Vector account itself, or the nonce account of a lane, as `Advance` lists it.
    pub nonce_or_vector: UncheckedAccount,
}

/// The accounts that a relayed cancel adds after the pause. It pays from the vault, so it runs only
/// while the verifier runs, and only under the wallet's own scope.
#[derive(Accounts)]
#[accounts_program_id(NO_PROGRAM)]
pub struct RelayAccounts {
    #[account(owner = REGISTRY @ VectorTextError::CancelRelayScope)]
    pub scope: UncheckedAccount,
}

pub fn verify<P: VerifierProgram>(
    verify: &VerifyAccounts<'_>,
    remaining: &[AccountView],
    transaction: &Transaction<'_>,
    args: CancelArgs<'_>,
    held: HeldSignature,
) -> Result<()> {
    let (accounts, _, ()) = CancelAccounts::try_accounts(&P::ID, remaining, &[])?;
    let remaining = remaining.get(CancelAccounts::HEADER_SIZE..).ok_or(ProgramError::NotEnoughAccountKeys)?;
    let inputs = SignatureInputs::read(held, remaining)?;
    let deployment = P::DEPLOYMENT;
    let vector = verify.vector;
    let nonce_or_vector = accounts.nonce_or_vector.account();
    let paid = Shape::check_cancel(transaction, &deployment, vector.address(), nonce_or_vector.address())?;

    let data = vector.try_borrow()?;
    let wallet = Wallet::read(vector.address(), &data, &deployment, P::Scheme::KEY_LEN)?;
    let relay = match paid {
        Some(shape) => Some(relay_fee::<P>(&wallet, &shape, inputs.remaining)?),
        None if inputs.remaining.is_empty() => None,
        None => return Err(VectorTextError::CancelArguments.into()),
    };

    let lane = (nonce_or_vector.address() != vector.address()).then_some(nonce_or_vector);
    let nonce = effective_nonce::<P>(&wallet, lane)?;
    let lane_address = lane.map(|view| SpecAddress(view.address().to_bytes()));
    let cancel = vector_cancel_message(P::CLUSTER, lane_address.as_ref(), &nonce, relay.as_ref());

    let signature = OwnerSignature { envelope: args.envelope, signature: args.signature, buffer: inputs.buffer };
    let identity = Identity::read(&data, P::Scheme::KEY_LEN)?;
    signature.check_identity::<P>(&identity, &[cancel.as_bytes()]).map_err(|_| VectorTextError::CancelSignature.into())
}

/// The fee that the `Passthrough` after `Advance` pays. It holds one System transfer from the vault
/// to a signer of the transaction, and nothing else.
fn relay_fee<P: VerifierProgram>(wallet: &Wallet, shape: &Shape<'_>, accounts: &[AccountView]) -> Result<RelayFee> {
    let transfer = CancelTransfer::read(shape)?;
    let after_pause = accounts.split_first().map(|(_, rest)| rest.len());
    require!(after_pause == Some(RelayAccounts::HEADER_SIZE), VectorTextError::CancelArguments);

    let AfterPause { accounts: relay, .. } = AfterPause::<RelayAccounts>::read::<P>(accounts)?;
    require!(wallet.has_own_scope() && relay.scope.address() == &wallet.scope()?, VectorTextError::CancelRelayScope);
    require_editable_unguarded_scope(&relay.scope.try_borrow()?)?;

    transfer.fee(shape, wallet)
}
