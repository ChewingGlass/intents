//! `Verify` of an intent: the calls that the `Passthrough` runs as the wallet, the registry check
//! that renders their text, and the owner's signature over that text and the suffix.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_spec::registry::checks::BundleForm;
use intents_vector_text::args::{IntentCheck, IntentRequest};
use intents_vector_text::calls::{CallsKind, PassedCalls, WalletAddresses};
use intents_vector_text::shape::Shape;
use intents_vector_text::transaction::Transaction;
use intents_vector_text::vector::VectorHeader;
use intents_vector_text::wallet::Wallet;
use intents_vector_text::{vector_message_suffix, VectorTextError, REGISTRY};

use crate::instructions::VerifyAccounts;
use crate::owner::SignedRequest;
use crate::registry::RegistryCheck;
use crate::state::AfterPause;
use crate::{SignatureScheme, VerifierProgram, NO_PROGRAM};

/// The accounts of an intent after those of `Verify` and the pause. The signature buffer, if the
/// request names one, and then the tail follow.
#[derive(Accounts)]
#[accounts_program_id(NO_PROGRAM)]
#[allow(dead_code, reason = "only the constraints read these accounts")]
pub struct IntentAccounts {
    #[account(
        address = REGISTRY @ ProgramError::IncorrectProgramId,
        constraint = registry.executable() @ ProgramError::IncorrectProgramId
    )]
    pub registry: UncheckedAccount,
    /// The Vector account itself, or the nonce account of a lane, as `Advance` lists it.
    pub nonce_or_vector: UncheckedAccount,
}

pub fn verify<P: VerifierProgram>(
    verify: &VerifyAccounts<'_>,
    remaining: &[AccountView],
    transaction: &Transaction<'_>,
    request: IntentRequest<'_>,
    signed: SignedRequest<'_>,
) -> Result<()> {
    let AfterPause { accounts, remaining } = AfterPause::<IntentAccounts>::read::<P>(remaining)?;
    let inputs = signed.read_buffer(remaining)?;
    let vector = verify.vector;
    let nonce_or_vector = accounts.nonce_or_vector.account();

    let wallet = Wallet::read(vector.address(), &vector.try_borrow()?, &P::DEPLOYMENT, P::Scheme::KEY_LEN)?;
    let shape = Shape::check(transaction, &P::DEPLOYMENT, vector.address(), nonce_or_vector.address())?;
    let nonce = effective_nonce::<P>(&wallet, shape.has_lane.then_some(nonce_or_vector))?;
    let calls = passed_calls(&shape, &wallet, inputs.remaining)?;

    let check =
        RegistryCheck { tail: inputs.remaining, principal: wallet.system(), calls: &calls.indexed, text: request.text };

    match (request.check, calls.kind) {
        (IntentCheck::Render, CallsKind::Execute) => check.render(BundleForm::Steps)?,
        (IntentCheck::Direct(direct), CallsKind::Direct { authority, closes_vector }) => {
            if closes_vector {
                require_unmigrated(vector)?;
            }

            check.direct(&authority, direct)?;
        }
        (IntentCheck::Render, CallsKind::Direct { .. }) | (IntentCheck::Direct(_), CallsKind::Execute) => {
            return Err(ProgramError::InvalidInstructionData);
        }
    }

    let suffix = vector_message_suffix(P::CLUSTER, &nonce);

    inputs.owner.check::<P>(vector, &[request.text, suffix.as_bytes()])
}

/// The calls of the `Passthrough` over the tail, which the registry check reads by index.
pub fn passed_calls(shape: &Shape<'_>, wallet: &Wallet, tail: &[AccountView]) -> Result<PassedCalls> {
    let addresses: Vec<&Address> = tail.iter().map(AccountView::address).collect();

    PassedCalls::extract(shape, &WalletAddresses::of(wallet, shape.has_lane)?, &addresses)
}

/// Refuses a `Close` of a Vector account that `Migrate` moved. Vector lets the first key create
/// the address again, and with it the system wallet and all that it holds or controls. The seed
/// commits to the whole stored key, scope tail included, so a `Migrate` that changes only the scope
/// also makes every later `Close` fail. `Withdraw` still moves the lamports out.
fn require_unmigrated(vector: &AccountView) -> Result<()> {
    require!(!VectorHeader::is_migrated(&vector.try_borrow()?)?, VectorTextError::MigratedClose);

    Ok(())
}

/// The nonce that the text signs: the main nonce, or the hash of the lane's nonce with it.
pub fn effective_nonce<P: VerifierProgram>(wallet: &Wallet, lane: Option<&AccountView>) -> Result<[u8; 32]> {
    let Some(lane) = lane else { return Ok(wallet.main_nonce()) };
    require!(lane.owned_by(&P::VECTOR_PROGRAM), ProgramError::InvalidAccountOwner);

    wallet.lane_nonce(lane.address(), &lane.try_borrow()?)
}
