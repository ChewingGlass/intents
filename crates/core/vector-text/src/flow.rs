//! A flow: several spans that one text signs. `Verify` checks the first span and renders a preview
//! of each later one. Each later span then runs after its own `BeginFlowStep`, which renders it
//! again against the state of that moment and compares the hash of the text.
//!
//! ```text
//! [Verify] [Advance] [Passthrough] [BeginFlowStep] [Passthrough] ...
//! ```

use intents_render::AtomicFlowText;
pub use intents_spec::registry::vector_flow::{BEGIN_FLOW_STEP, FLOW_INVOCATION};
use intents_spec::Address as SpecAddress;
use solana_address::Address;
use solana_program_error::ProgramError;

use crate::accounts::ScopeRoles;
use crate::args::StepArgs;
use crate::operation::Operation;
use crate::passthrough::SigningMode;
use crate::shape::Shape;
use crate::transaction::{Instruction, Transaction, INSTRUCTIONS_SYSVAR};
use crate::wallet::Wallet;
use crate::{Deployment, REGISTRY};

/// Each later step is a `BeginFlowStep` and a `Passthrough`.
pub const STAGED_STEP_INSTRUCTIONS: u8 = 2;

/// The spans of an invocation: one, or a flow of at least two.
pub struct Steps<'a> {
    pub count: u8,
    /// The accounts of the first span, at the start of the request's remaining accounts.
    pub first_len: usize,
    pub invocation: &'a [u8],
}

impl<'a> Steps<'a> {
    pub fn read(bytes: &'a [u8], account_count: usize) -> Result<Self, ProgramError> {
        match bytes {
            [FLOW_INVOCATION, count, first, invocation @ ..] if *count >= 2 => {
                let first_len = usize::from(*first);
                if first_len > account_count {
                    return Err(ProgramError::NotEnoughAccountKeys);
                }

                Ok(Self { count: *count, first_len, invocation })
            }
            _ => Ok(Self { count: 1, first_len: account_count, invocation: bytes }),
        }
    }
}

/// The signing mode and the window of the first span. Every step must match them.
pub struct FlowPolicy {
    pub mode: SigningMode,
    pub issued_at: u64,
}

/// What `Verify` and `BeginFlowStep` know of the wallet when they read a later step.
pub struct StepContext<'a> {
    pub transaction: &'a Transaction<'a>,
    pub deployment: &'a Deployment<'a>,
    pub wallet: &'a Wallet,
    pub nonce_or_vector: &'a Address,
    pub scope: &'a ScopeRoles,
}

/// A later step of a flow, as `Verify` reads it from its `BeginFlowStep`.
pub struct FlowStep<'a> {
    pub shape: Shape<'a>,
    pub args: StepArgs<'a>,
    pub last: bool,
    begin: Instruction<'a>,
    first_span_account: usize,
}

impl<'a> FlowStep<'a> {
    pub fn read(context: &StepContext<'a>, count: u8, step: u8) -> Result<Self, ProgramError> {
        let wallet = context.wallet.address();
        let offset =
            i64::from(step).checked_mul(i64::from(STAGED_STEP_INSTRUCTIONS)).ok_or(ProgramError::ArithmeticOverflow)?;
        let begin = context.transaction.relative(offset.saturating_add(1))?;
        let shape = Shape::at(
            context.transaction,
            context.deployment.vector,
            wallet,
            wallet != context.nonce_or_vector,
            offset.saturating_add(2),
        )?;

        let fixed = [wallet, &INSTRUCTIONS_SYSVAR, &REGISTRY, context.nonce_or_vector];
        if begin.program_id() != context.deployment.verifier {
            return Err(ProgramError::IncorrectProgramId);
        }

        let expected = fixed.into_iter().chain(context.scope.addresses());
        let first_span_account = expected.clone().count();
        for (index, key) in expected.enumerate() {
            if begin.key(index)? != key {
                return Err(ProgramError::InvalidArgument);
            }
        }

        let [BEGIN_FLOW_STEP, data @ ..] = begin.data() else {
            return Err(ProgramError::InvalidInstructionData);
        };

        let args = StepArgs::read(data)?;
        let last = count.checked_sub(1) == Some(step);

        Ok(Self { shape, args, last, begin, first_span_account })
    }

    /// The accounts of the step's span, in the order of its `BeginFlowStep`.
    pub fn span_accounts(&self) -> impl Iterator<Item = Result<&'a Address, ProgramError>> + '_ {
        (self.first_span_account..self.begin.account_count()).map(|index| self.begin.key(index))
    }

    /// Refuses a step whose span signs in another mode or names another window than the first.
    pub fn check_policy(&self, operation: &Operation, policy: &FlowPolicy) -> Result<(), ProgramError> {
        if operation.mode != policy.mode || self.args.issued_at() != policy.issued_at {
            return Err(ProgramError::InvalidArgument);
        }

        Ok(())
    }
}

/// A step is the last one when no `BeginFlowStep` of this verifier follows its `Passthrough`.
/// `Verify` fixes the step count and refuses a fee on any other step. This check refuses it here too.
pub fn is_last_step(transaction: &Transaction<'_>, verifier: &Address) -> Result<bool, ProgramError> {
    let next = transaction
        .current_index()
        .checked_add(usize::from(STAGED_STEP_INSTRUCTIONS))
        .ok_or(ProgramError::ArithmeticOverflow)?;
    if next >= transaction.len() {
        return Ok(true);
    }

    let later = transaction.at(next)?;
    let begins_step = later.program_id() == verifier && later.data().first() == Some(&BEGIN_FLOW_STEP);

    Ok(!begins_step)
}

/// The text of a flow: the signer, then each step's text.
pub struct FlowText(AtomicFlowText);

impl FlowText {
    pub fn new(wallet: &Wallet, mode: SigningMode) -> Self {
        let signer = match mode {
            SigningMode::Vector => wallet.address(),
            SigningMode::System => wallet.system(),
        };

        Self(AtomicFlowText::new(&SpecAddress(signer.to_bytes())))
    }

    pub fn push(&mut self, text: &[u8]) -> Result<(), ProgramError> {
        let text = core::str::from_utf8(text).map_err(|_| ProgramError::InvalidInstructionData)?;

        self.0.push(text).map_err(|_| ProgramError::InvalidInstructionData)
    }

    pub fn finish(self) -> alloc::string::String {
        self.0.finish()
    }
}
