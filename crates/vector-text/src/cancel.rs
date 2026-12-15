//! A cancel moves one nonce of a wallet and runs nothing as the wallet. Each lane's text hashes the
//! main nonce, so a cancel of the main nonce stops every unsent text. A cancel of a lane stops only
//! that lane's texts. A cancel reads neither the scope nor the pause: it moves no funds, and an owner
//! must be able to stop signed texts during an incident.

use intents_spec::Address as SpecAddress;
use pinocchio::error::ProgramError;
use pinocchio::sysvars::instructions::Instructions;
use pinocchio::{AccountView, ProgramResult};

use crate::account::{verifier_account, Identity, Wallet};
use crate::args::CancelArgs;
use crate::error::VectorTextError;
use crate::verify::{HeldSignature, OwnerSignature, SignatureInputs, TextScheme};
use crate::{shape, text, Deployment};

/// The account after the nonce slot of a cancel.
pub const BUFFER_SLOT: usize = 4;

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
    if !inputs.remaining.is_empty() {
        return Err(VectorTextError::CancelArguments.into());
    }

    let instructions = Instructions::try_from(sysvar)?;
    shape::check_cancel(&instructions, deployment, vector.address(), nonce_or_vector.address())?;

    let data = verifier_account(vector, deployment)?;
    let wallet = Wallet::parse(vector, &data, deployment, S::KEY_LEN)?;
    let lane = (nonce_or_vector.address() != vector.address()).then_some(nonce_or_vector);
    let nonce = wallet.effective_nonce(lane)?;
    let lane_address = lane.map(|view| SpecAddress(view.address().to_bytes()));
    let cancel = text::vector_cancel_message(deployment.cluster, lane_address.as_ref(), &nonce);

    let signature = OwnerSignature { envelope: args.envelope, inline: args.signature, buffer: inputs.buffer };
    let identity = Identity::read(&data, S::KEY_LEN)?;
    signature
        .check_identity::<S>(deployment, &identity, &[cancel.as_bytes()])
        .map_err(|_| VectorTextError::CancelSignature.into())
}
