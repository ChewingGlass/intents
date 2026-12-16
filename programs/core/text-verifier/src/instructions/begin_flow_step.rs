use anchor_lang::prelude::*;
use intents_vector_text::args::StepArgs;
use intents_vector_text::flow::{is_last_step, BEGIN_FLOW_STEP};
use intents_vector_text::shape::Shape;
use intents_vector_text::transaction::Transaction;
use intents_vector_text::wallet::Wallet;

use super::own_data;
use crate::scope::ScopeAccounts;
use crate::{span, SignatureScheme, VerifierProgram};

/// The accounts of `BeginFlowStep` that the handler reads.
pub struct BeginFlowStepAccounts<'a> {
    pub vector: &'a AccountView,
    pub instructions: &'a AccountView,
    pub nonce_or_vector: &'a AccountView,
}

/// The accounts struct of `BeginFlowStep`. `program!` stamps it, because it checks the owner of the
/// Vector account against the cluster's Vector program.
pub trait BeginFlowStepAccountsStruct: Bumps {
    fn begin_flow_step_accounts(&self) -> BeginFlowStepAccounts<'_>;
}

/// Checks a later step of a flow against the current state, right before its `Passthrough`. The
/// `Verify` of the flow checked the hash of this step's text with the owner's signature. The span's
/// accounts follow the scope's accounts.
pub fn begin_flow_step<P: VerifierProgram, A: BeginFlowStepAccountsStruct>(ctx: &mut Context<A>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let accounts = ctx.accounts.begin_flow_step_accounts();
    let deployment = P::DEPLOYMENT;
    let sysvar = accounts.instructions.try_borrow()?;
    let transaction = Transaction::read(&sysvar)?;
    let args = StepArgs::read(own_data(&transaction, &P::ID, BEGIN_FLOW_STEP)?)?;
    let vector = accounts.vector.address();
    let has_lane = vector != accounts.nonce_or_vector.address();
    let shape = Shape::at(&transaction, &P::VECTOR_PROGRAM, vector, has_lane, 1)?;
    let wallet = Wallet::read(vector, &accounts.vector.try_borrow()?, &deployment, P::Scheme::KEY_LEN)?;
    let scope = ScopeAccounts::read(&wallet.scope()?, &remaining)?;
    let last_step = is_last_step(&transaction, &P::ID)?;
    let operation = span::check_operation(&shape, &wallet, args.invocation, scope.remaining, last_step)?;
    let intent = span::inner_intent::<P>(&operation, scope.remaining, &wallet, &shape, &scope)?;
    let begun = intent.begin_for_passed_span(
        args.issued_at(),
        scope.check(accounts.vector, accounts.instructions),
        operation.declared_outflow(),
    )?;

    let text = begun.text()?;
    args.check_text(&text)?;

    Ok(())
}
