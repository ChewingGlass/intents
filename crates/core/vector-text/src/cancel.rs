//! A cancel moves one nonce of a wallet. Each lane's text hashes the main nonce, so a cancel of the
//! main nonce stops every unsent text. A cancel of a lane stops only that lane's texts. An unpaid
//! cancel reads neither the scope nor the pause: it moves no funds, and an owner must be able to stop
//! signed texts during an incident.
//!
//! A relayed cancel also pays the relay fee from the vault, outside any registry check. It runs only
//! while the verifier runs, and only under an editable own scope with no guard: the owner's key is
//! that scope's authority, and an intent under it can pay any relay fee. Any other scope limits the
//! key and refuses a relayed cancel. The owner then sends an unpaid cancel.

use intents_bunker_text::RelayFee;
use intents_inner_intent::REGISTRY;
use intents_spec::scope::{Scope, ScopeLock};
use intents_spec::Address as SpecAddress;
use pinocchio::error::ProgramError;
use pinocchio::sysvars::instructions::Instructions;
use pinocchio::{AccountView, ProgramResult};

use crate::account::{verifier_account, Identity, Wallet};
use crate::args::CancelArgs;
use crate::error::VectorTextError;
use crate::passthrough::{Passthrough, SigningMode};
use crate::shape::{account, Shape};
use crate::verify::{HeldSignature, OwnerSignature, SignatureInputs, TextScheme};
use crate::{pause, relay, shape, text, Deployment};

/// The account after the nonce slot of a cancel.
pub const BUFFER_SLOT: usize = 4;
/// The fee transfer's program, source and recipient follow the sysvar and the wallet.
const FEE_PROGRAM_AT: usize = 2;
const FEE_RECIPIENT_AT: usize = 4;

pub fn verify<S: TextScheme>(
    deployment: &Deployment<'_>,
    accounts: &[AccountView],
    args: CancelArgs<'_>,
    held: HeldSignature,
) -> ProgramResult {
    let [vector, _message, sysvar, nonce_or_vector, remaining @ ..] = accounts else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    let inputs = SignatureInputs::read(held, remaining)?;
    let instructions = Instructions::try_from(sysvar)?;
    let paid = shape::check_cancel(&instructions, deployment, vector.address(), nonce_or_vector.address())?;

    let data = verifier_account(vector, deployment)?;
    let wallet = Wallet::parse(vector, &data, deployment, S::KEY_LEN)?;
    let relay = match paid {
        Some(shape) => Some(relay_fee(deployment, &wallet, &shape, inputs.remaining)?),
        None if inputs.remaining.is_empty() => None,
        None => return Err(VectorTextError::CancelArguments.into()),
    };

    let lane = (nonce_or_vector.address() != vector.address()).then_some(nonce_or_vector);
    let nonce = wallet.effective_nonce(lane)?;
    let lane_address = lane.map(|view| SpecAddress(view.address().to_bytes()));
    let cancel = text::vector_cancel_message(deployment.cluster, lane_address.as_ref(), &nonce, relay.as_ref());

    let signature = OwnerSignature { envelope: args.envelope, inline: args.signature, buffer: inputs.buffer };
    let identity = Identity::read(&data, S::KEY_LEN)?;
    signature
        .check_identity::<S>(deployment, &identity, &[cancel.as_bytes()])
        .map_err(|_| VectorTextError::CancelSignature.into())
}

/// The fee that the `Passthrough` after `Advance` pays. It holds one System transfer from the vault
/// to a signer of the transaction, and nothing else.
fn relay_fee(
    deployment: &Deployment<'_>,
    wallet: &Wallet<'_>,
    shape: &Shape<'_>,
    accounts: &[AccountView],
) -> Result<RelayFee, ProgramError> {
    let passthrough = Passthrough::try_from(shape.operation.get_instruction_data())?;
    let mut calls = passthrough.calls();
    let (Some(transfer), None, SigningMode::System) = (calls.next().transpose()?, calls.next(), passthrough.mode)
    else {
        return Err(VectorTextError::CancelNotAlone.into());
    };

    let [pause_account, scope] = accounts else {
        return Err(VectorTextError::CancelArguments.into());
    };
    pause::require_running(deployment.verifier, pause_account)?;
    require_editable_own_scope(wallet, scope)?;

    let recipient = account(&shape.operation, FEE_RECIPIENT_AT)?;
    let amount = relay::read(shape, transfer, FEE_PROGRAM_AT, wallet.system(), recipient)?;

    Ok(RelayFee { mint: SpecAddress::default(), amount, recipient: SpecAddress(recipient.to_bytes()) })
}

fn require_editable_own_scope(wallet: &Wallet<'_>, view: &AccountView) -> ProgramResult {
    let refused = || ProgramError::from(VectorTextError::CancelRelayScope);
    if !wallet.has_own_scope() || view.address() != &wallet.scope()? || !view.owned_by(&REGISTRY) {
        return Err(refused());
    }

    let data = view.try_borrow()?;
    let scope = Scope::parse(&data).map_err(|_| ProgramError::InvalidAccountData)?;
    let unguarded = scope.header.guard().map_err(|_| ProgramError::InvalidAccountData)?.is_none();
    let editable = matches!(scope.header.lock(), Ok(ScopeLock::Editable));

    (unguarded && editable).then_some(()).ok_or_else(refused)
}
