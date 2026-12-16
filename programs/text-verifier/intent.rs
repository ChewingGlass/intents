//! `Verify` of an intent: the spans that the transaction runs as the wallet, the registry's text of
//! each, and the owner's signature over the whole text.

use anchor_lang::prelude::*;
use intents_vector_text::args::VerifyArgs;
use intents_vector_text::flow::Steps;
use intents_vector_text::shape::Shape;
use intents_vector_text::signature::HeldSignature;
use intents_vector_text::text::SignedText;
use intents_vector_text::transaction::Transaction;
use intents_vector_text::wallet::Wallet;
use intents_vector_text::{VectorTextError, REGISTRY};

use crate::verifier::flow::{FirstSpan, FlowContext};
use crate::verifier::instructions::Verify;
use crate::verifier::owner::{OwnerSignature, SignatureInputs};
use crate::verifier::scope::ScopeAccounts;
use crate::verifier::state::{PauseV1, PAUSE_SEED};
use crate::verifier::{deployment, span, SignatureScheme, CLUSTER, VECTOR_PROGRAM};

/// The accounts of an intent after those of `Verify`. The scope's accounts and the first span's
/// accounts follow.
#[derive(Accounts)]
#[allow(dead_code, reason = "only the constraints read these accounts")]
pub struct IntentAccounts {
    #[account(seeds = [PAUSE_SEED], bump, constraint = pause.running()? @ VectorTextError::Paused)]
    pub pause: Account<PauseV1>,
    #[account(
        address = REGISTRY @ ProgramError::IncorrectProgramId,
        constraint = registry.executable() @ ProgramError::IncorrectProgramId
    )]
    pub registry: UncheckedAccount,
    /// The Vector account itself, or the nonce account of a lane, as `Advance` lists it.
    pub nonce_or_vector: UncheckedAccount,
}

pub fn verify<S: SignatureScheme>(
    verify: &Verify,
    remaining: &[AccountView],
    transaction: &Transaction<'_>,
    args: VerifyArgs<'_>,
    held: HeldSignature,
) -> Result<()> {
    let (accounts, _, ()) = IntentAccounts::try_accounts(&crate::ID, remaining, &[])?;
    let remaining = remaining.get(IntentAccounts::HEADER_SIZE..).ok_or(ProgramError::NotEnoughAccountKeys)?;
    let inputs = SignatureInputs::read(held, remaining)?;
    let deployment = deployment();
    let vector = verify.vector.account();
    let nonce_or_vector = accounts.nonce_or_vector.account();

    let wallet = Wallet::read(vector.address(), &vector.try_borrow()?, &deployment, S::KEY_LEN)?;
    let scope = ScopeAccounts::read(&wallet.scope()?, inputs.remaining)?;
    let steps = Steps::read(args.invocation, scope.remaining.len())?;
    let first = scope.remaining.get(..steps.first_len).ok_or(ProgramError::NotEnoughAccountKeys)?;
    let shape = Shape::check(transaction, &deployment, vector.address(), nonce_or_vector.address(), steps.count)?;
    let nonce = effective_nonce(&wallet, shape.has_lane.then_some(nonce_or_vector))?;

    let operation = span::check_operation(&shape, &wallet, steps.invocation, first, steps.count == 1)?;
    let sysvar = verify.instructions.account();
    let begun = span::inner_intent(&operation, first, &wallet, &shape, &scope)?.begin_for_passed_span(
        args.issued_at,
        scope.check(vector, sysvar),
        operation.declared_outflow(),
    )?;

    let flow = FlowContext {
        transaction,
        deployment: &deployment,
        wallet: &wallet,
        scope: &scope,
        nonce_or_vector,
        vector,
        sysvar,
    };

    let first = FirstSpan { text: begun.text()?, mode: operation.mode, issued_at: args.issued_at };
    let span = flow.text(&steps, first)?;

    let relay = operation.relay.as_ref().or(span.relay.as_ref());
    let text = SignedText::new(span.rendered.as_ref(), relay, CLUSTER, &nonce)?;
    let signature = OwnerSignature { envelope: args.envelope, signature: args.signature, buffer: inputs.buffer };

    signature.check::<S>(vector, &text.parts())
}

/// The nonce that the text signs: the main nonce, or the hash of the lane's nonce with it.
pub fn effective_nonce(wallet: &Wallet, lane: Option<&AccountView>) -> Result<[u8; 32]> {
    let Some(lane) = lane else { return Ok(wallet.main_nonce()) };
    require!(lane.owned_by(&VECTOR_PROGRAM), ProgramError::InvalidAccountOwner);

    wallet.lane_nonce(lane.address(), &lane.try_borrow()?)
}
