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
use intents_vector_text::REGISTRY;

use crate::flow::{FirstSpan, FlowContext};
use crate::instructions::VerifyAccounts;
use crate::owner::{OwnerSignature, SignatureInputs};
use crate::scope::ScopeAccounts;
use crate::state::AfterPause;
use crate::{span, SignatureScheme, VerifierProgram, NO_PROGRAM};

/// The accounts of an intent after those of `Verify` and the pause. The scope's accounts and the
/// first span's accounts follow.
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
    args: VerifyArgs<'_>,
    held: HeldSignature,
) -> Result<()> {
    let AfterPause { accounts, remaining } = AfterPause::<IntentAccounts>::read::<P>(remaining)?;
    let inputs = SignatureInputs::read(held, remaining)?;
    let deployment = P::DEPLOYMENT;
    let vector = verify.vector;
    let nonce_or_vector = accounts.nonce_or_vector.account();

    let wallet = Wallet::read(vector.address(), &vector.try_borrow()?, &deployment, P::Scheme::KEY_LEN)?;
    let scope = ScopeAccounts::read(&wallet.scope()?, inputs.remaining)?;
    let steps = Steps::read(args.invocation, scope.remaining.len())?;
    let first = scope.remaining.get(..steps.first_len).ok_or(ProgramError::NotEnoughAccountKeys)?;
    let shape = Shape::check(transaction, &deployment, vector.address(), nonce_or_vector.address(), steps.count)?;
    let nonce = effective_nonce::<P>(&wallet, shape.has_lane.then_some(nonce_or_vector))?;

    let operation = span::check_operation(&shape, &wallet, steps.invocation, first, steps.count == 1)?;
    let sysvar = verify.instructions;
    let begun = span::inner_intent::<P>(&operation, first, &wallet, &shape, &scope)?.begin_for_passed_span(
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
    let span = flow.text::<P>(&steps, first)?;

    let relay = operation.relay.as_ref().or(span.relay.as_ref());
    let text = SignedText::new(span.rendered.as_ref(), relay, P::CLUSTER, &nonce)?;
    let signature = OwnerSignature { envelope: args.envelope, signature: args.signature, buffer: inputs.buffer };

    signature.check::<P>(vector, &text.parts())
}

/// The nonce that the text signs: the main nonce, or the hash of the lane's nonce with it.
pub fn effective_nonce<P: VerifierProgram>(wallet: &Wallet, lane: Option<&AccountView>) -> Result<[u8; 32]> {
    let Some(lane) = lane else { return Ok(wallet.main_nonce()) };
    require!(lane.owned_by(&P::VECTOR_PROGRAM), ProgramError::InvalidAccountOwner);

    wallet.lane_nonce(lane.address(), &lane.try_borrow()?)
}
