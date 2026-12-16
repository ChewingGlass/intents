//! The text of a flow. `intents_vector_text::flow` gives the shape. For each later step, `Verify`
//! asks the registry for a preview of its text.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_vector_text::flow::{FlowPolicy, FlowStep, FlowText, StepContext, Steps};
use intents_vector_text::operation::Relay;
use intents_vector_text::passthrough::SigningMode;
use intents_vector_text::transaction::Transaction;
use intents_vector_text::wallet::Wallet;
use intents_vector_text::Deployment;
use pinocchio::account::Ref;

use crate::scope::ScopeAccounts;
use crate::{span, VerifierProgram};

/// What the first span gives a flow: its text, as the registry wrote it, and its terms.
pub struct FirstSpan<'a> {
    pub text: Ref<'a, [u8]>,
    pub mode: SigningMode,
    pub issued_at: u64,
}

pub enum Rendered<'a> {
    Single(Ref<'a, [u8]>),
    Flow(String),
}

impl AsRef<[u8]> for Rendered<'_> {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Single(text) => text,
            Self::Flow(text) => text.as_bytes(),
        }
    }
}

/// The text of the signed span and the relay fee that the last step pays, if any.
pub struct SpanText<'a> {
    pub rendered: Rendered<'a>,
    pub relay: Option<Relay>,
}

pub struct FlowContext<'a> {
    pub transaction: &'a Transaction<'a>,
    pub deployment: &'a Deployment<'a>,
    pub wallet: &'a Wallet,
    pub scope: &'a ScopeAccounts<'a>,
    pub nonce_or_vector: &'a AccountView,
    pub vector: &'a AccountView,
    pub sysvar: &'a AccountView,
}

impl FlowContext<'_> {
    #[inline(never)]
    pub fn text<'t, P: VerifierProgram>(&self, steps: &Steps<'_>, first: FirstSpan<'t>) -> Result<SpanText<'t>> {
        if steps.count == 1 {
            return Ok(SpanText { rendered: Rendered::Single(first.text), relay: None });
        }

        let policy = FlowPolicy { mode: first.mode, issued_at: first.issued_at };
        let mut flow = FlowText::new(self.wallet, first.mode);
        flow.push(&first.text)?;
        drop(first.text);

        let roles = self.scope.roles();
        let context = StepContext {
            transaction: self.transaction,
            deployment: self.deployment,
            wallet: self.wallet,
            nonce_or_vector: self.nonce_or_vector.address(),
            scope: &roles,
        };

        let mut relay = None;
        for step in 1..steps.count {
            relay =
                self.append_step::<P>(&context, FlowStep::read(&context, steps.count, step)?, &policy, &mut flow)?;
        }

        Ok(SpanText { rendered: Rendered::Flow(flow.finish()), relay })
    }

    /// Only the last step can pay the relay fee, so the last call decides the flow's relay.
    fn append_step<P: VerifierProgram>(
        &self,
        context: &StepContext<'_>,
        step: FlowStep<'_>,
        policy: &FlowPolicy,
        flow: &mut FlowText,
    ) -> Result<Option<Relay>> {
        let accounts = step
            .span_accounts()
            .map(|key| {
                let key = key?;
                self.scope
                    .remaining
                    .iter()
                    .find(|view| view.address() == key)
                    .copied()
                    .ok_or(ProgramError::NotEnoughAccountKeys)
            })
            .collect::<Result<Vec<AccountView>>>()?;
        let operation = span::check_operation(&step.shape, context.wallet, step.args.invocation, &accounts, step.last)?;
        step.check_policy(&operation, policy)?;

        let text = span::inner_intent::<P>(&operation, &accounts, context.wallet, &step.shape, self.scope)?
            .preview_passed_span(policy.issued_at, self.scope.check(self.vector, self.sysvar))?;
        step.args.check_text(&text)?;
        flow.push(&text)?;

        Ok(operation.relay)
    }
}
