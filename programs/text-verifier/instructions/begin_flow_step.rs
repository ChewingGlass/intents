use anchor_lang::prelude::*;
use intents_vector_text::args::StepArgs;
use intents_vector_text::flow::{is_last_step, BEGIN_FLOW_STEP};
use intents_vector_text::shape::Shape;
use intents_vector_text::transaction::{Transaction, INSTRUCTIONS_SYSVAR};
use intents_vector_text::wallet::Wallet;
use intents_vector_text::REGISTRY;

use super::own_data;
use crate::verifier::scope::ScopeAccounts;
use crate::verifier::{deployment, span, SignatureScheme, VECTOR_PROGRAM};

/// Checks a later step of a flow against the current state, right before its `Passthrough`. The
/// `Verify` of the flow checked the hash of this step's text with the owner's signature. The span's
/// accounts follow the scope's accounts.
#[derive(Accounts)]
pub struct BeginFlowStep {
    #[account(owner = VECTOR_PROGRAM @ ProgramError::InvalidAccountOwner)]
    pub vector: UncheckedAccount,
    #[account(address = INSTRUCTIONS_SYSVAR @ ProgramError::UnsupportedSysvar)]
    pub instructions: UncheckedAccount,
    #[account(
        address = REGISTRY @ ProgramError::InvalidArgument,
        constraint = registry.executable() @ ProgramError::InvalidArgument
    )]
    pub registry: UncheckedAccount,
    pub nonce_or_vector: UncheckedAccount,
}

pub fn begin_flow_step<S: SignatureScheme>(ctx: &mut Context<BeginFlowStep>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let accounts = &ctx.accounts;
    let deployment = deployment();
    let sysvar = accounts.instructions.try_borrow()?;
    let transaction = Transaction::read(&sysvar)?;
    let args = StepArgs::read(own_data(&transaction, BEGIN_FLOW_STEP)?)?;
    let vector = accounts.vector.address();
    let has_lane = vector != accounts.nonce_or_vector.address();
    let shape = Shape::at(&transaction, &crate::verifier::VECTOR_PROGRAM, vector, has_lane, 1)?;
    let wallet = Wallet::read(vector, &accounts.vector.try_borrow()?, &deployment, S::KEY_LEN)?;
    let scope = ScopeAccounts::read(&wallet.scope()?, &remaining)?;
    let last_step = is_last_step(&transaction, &crate::ID)?;
    let operation = span::check_operation(&shape, &wallet, args.invocation, scope.remaining, last_step)?;
    let begun = span::inner_intent(&operation, scope.remaining, &wallet, &shape, &scope)?.begin_for_passed_span(
        args.issued_at,
        scope.check(accounts.vector.account(), accounts.instructions.account()),
        operation.declared_outflow(),
    )?;

    let text = begun.text()?;
    args.check_text(&text)?;

    Ok(())
}
