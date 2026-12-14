use alloc::{string::String, vec::Vec};
use core::ops::Deref;

use pinocchio::account::Ref;
use pinocchio::error::ProgramError;
use pinocchio::sysvars::instructions::{Instructions, IntrospectedInstruction, INSTRUCTIONS_ID};
use pinocchio::{AccountView, Address, ProgramResult};
use sdp_intents_inner_intent::REGISTRY;
use sdp_intents_render::AtomicFlowText;
pub use sdp_intents_spec::vector_flow::{BEGIN_FLOW_STEP, FLOW_INVOCATION};
use sdp_intents_spec::Address as SpecAddress;

use crate::account::{scope_account, ScopeAccount, Wallet};
use crate::passthrough::SigningMode;
use crate::shape::{account, Shape};
use crate::verify::{Operation, Relay, TextScheme};
use crate::Deployment;

pub(crate) const STAGED_STEP_INSTRUCTIONS: u8 = 2;

pub struct Steps<'a> {
    pub count: u8,
    pub first: &'a [AccountView],
    pub invocation: &'a [u8],
    accounts: &'a [AccountView],
}

impl<'a> Steps<'a> {
    pub fn read(bytes: &'a [u8], accounts: &'a [AccountView]) -> Result<Self, ProgramError> {
        match bytes {
            [FLOW_INVOCATION, count, first, invocation @ ..] if *count >= 2 => {
                let first = accounts.get(..usize::from(*first)).ok_or(ProgramError::NotEnoughAccountKeys)?;

                Ok(Self { count: *count, first, invocation, accounts })
            }
            _ => Ok(Self { count: 1, first: accounts, invocation: bytes, accounts }),
        }
    }

    fn step_accounts(
        &self,
        instruction: &IntrospectedInstruction<'_>,
        first: usize,
    ) -> Result<Vec<AccountView>, ProgramError> {
        (first..instruction.num_account_metas())
            .map(|index| {
                let key = account(instruction, index)?;
                self.accounts
                    .iter()
                    .find(|view| view.address() == key)
                    .copied()
                    .ok_or(ProgramError::NotEnoughAccountKeys)
            })
            .collect()
    }
}

pub struct First<'a> {
    pub text: Ref<'a, [u8]>,
    pub mode: SigningMode,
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

/// The text of the signed span and the relay fee that the span pays, if any.
pub(crate) struct SpanText<'a> {
    pub rendered: Rendered<'a>,
    pub relay: Option<Relay>,
}

pub struct Context<'a, T: Deref<Target = [u8]>> {
    pub deployment: &'a Deployment<'a>,
    pub instructions: &'a Instructions<T>,
    pub wallet: &'a Wallet<'a>,
    pub nonce: &'a Address,
    pub scope: ScopeAccount<'a>,
    pub vector: &'a AccountView,
    pub sysvar: &'a AccountView,
}

struct Policy {
    mode: SigningMode,
    issued_at: u64,
}

impl<T: Deref<Target = [u8]>> Context<'_, T> {
    #[inline(never)]
    pub(crate) fn text<'a>(
        &self,
        steps: &Steps<'_>,
        first: First<'a>,
        issued_at: u64,
    ) -> Result<SpanText<'a>, ProgramError> {
        if steps.count == 1 {
            return Ok(SpanText { rendered: Rendered::Single(first.text), relay: None });
        }

        let signer = match first.mode {
            SigningMode::Vector => self.wallet.address(),
            SigningMode::System => self.wallet.system(),
        };
        let policy = Policy { mode: first.mode, issued_at };
        let mut flow = AtomicFlowText::new(&SpecAddress(signer.to_bytes()));
        append(&mut flow, &first.text)?;
        drop(first.text);

        let mut relay = None;
        for step in 1..steps.count {
            relay = self.append_step(steps, step, &policy, &mut flow)?;
        }

        Ok(SpanText { rendered: Rendered::Flow(flow.finish()), relay })
    }

    /// Only the last step can pay the relay fee, so the last call decides the flow's relay.
    fn append_step(
        &self,
        steps: &Steps<'_>,
        step: u8,
        policy: &Policy,
        flow: &mut AtomicFlowText,
    ) -> Result<Option<Relay>, ProgramError> {
        let last_step = steps.count.checked_sub(1) == Some(step);
        let offset =
            i64::from(step).checked_mul(i64::from(STAGED_STEP_INSTRUCTIONS)).ok_or(ProgramError::ArithmeticOverflow)?;
        let begin = self.instructions.get_instruction_relative(offset.saturating_add(1))?;
        let shape = Shape::at(
            self.instructions,
            self.deployment.vector,
            self.wallet.address(),
            self.wallet.address() != self.nonce,
            offset.saturating_add(2),
        )?;
        let expected = [self.wallet.address(), &INSTRUCTIONS_ID, &REGISTRY, self.nonce];
        if begin.get_program_id() != self.deployment.verifier {
            return Err(ProgramError::IncorrectProgramId);
        }

        let expected = expected.into_iter().chain(self.scope.roles().map(AccountView::address));
        let first = expected.clone().count();
        for (index, key) in expected.enumerate() {
            if account(&begin, index)? != key {
                return Err(ProgramError::InvalidArgument);
            }
        }

        let [BEGIN_FLOW_STEP, data @ ..] = begin.get_instruction_data() else {
            return Err(ProgramError::InvalidInstructionData);
        };
        let args = StepArgs::read(data)?;
        let accounts = steps.step_accounts(&begin, first)?;
        let operation = Operation::check(&shape, self.wallet, args.invocation, &accounts, last_step)?;
        if operation.mode != policy.mode || args.issued_at != policy.issued_at {
            return Err(ProgramError::InvalidArgument);
        }

        let text = operation
            .intent(self.deployment.vector, &shape, self.scope)?
            .preview_passed_span(policy.issued_at, self.scope.check(self.vector, self.sysvar))?;
        args.check_text(&text)?;
        append(flow, &text)?;

        Ok(operation.relay)
    }
}

fn append(flow: &mut AtomicFlowText, text: &[u8]) -> ProgramResult {
    let text = core::str::from_utf8(text).map_err(|_| ProgramError::InvalidInstructionData)?;

    flow.push(text).map_err(|_| ProgramError::InvalidInstructionData)
}

struct StepArgs<'a> {
    issued_at: u64,
    text_hash: &'a [u8; 32],
    invocation: &'a [u8],
}

impl<'a> StepArgs<'a> {
    fn read(data: &'a [u8]) -> Result<Self, ProgramError> {
        let (issued_at, rest) = data.split_first_chunk().ok_or(ProgramError::InvalidInstructionData)?;
        let (text_hash, invocation) = rest.split_first_chunk().ok_or(ProgramError::InvalidInstructionData)?;

        Ok(Self { issued_at: u64::from_le_bytes(*issued_at), text_hash, invocation })
    }

    fn check_text(&self, text: &[u8]) -> ProgramResult {
        if solana_sha256_hasher::hash(text).as_ref() != self.text_hash {
            return Err(ProgramError::InvalidInstructionData);
        }

        Ok(())
    }
}

pub fn begin<S: TextScheme>(deployment: &Deployment<'_>, accounts: &[AccountView], data: &[u8]) -> ProgramResult {
    let [vector, sysvar, registry, nonce, remaining @ ..] = accounts else {
        return Err(ProgramError::NotEnoughAccountKeys);
    };
    if registry.address() != &REGISTRY
        || !registry.executable()
        || solana_instruction::syscalls::get_stack_height() != 1
    {
        return Err(ProgramError::InvalidArgument);
    }

    let instructions = Instructions::try_from(sysvar)?;
    let shape = Shape::at(&instructions, deployment.vector, vector.address(), vector.address() != nonce.address(), 1)?;
    let wallet = Wallet::read(vector, deployment, S::KEY_LEN)?;
    let args = StepArgs::read(data)?;
    let scope = scope_account(&wallet.scope()?, remaining)?;
    let last_step = is_last_step(&instructions, deployment.verifier)?;
    let operation = Operation::check(&shape, &wallet, args.invocation, scope.remaining, last_step)?;
    let begun = operation.intent(deployment.vector, &shape, scope)?.begin_for_passed_span(
        args.issued_at,
        scope.check(vector, sysvar),
        operation.declared_outflow(),
    )?;
    let text = begun.text()?;

    args.check_text(&text)
}

/// A step is the last one when no `BeginFlowStep` of this verifier follows its `Passthrough`.
/// `verify` fixes the step count and refuses a fee on any other step. This check refuses it here too.
fn is_last_step<T: Deref<Target = [u8]>>(
    instructions: &Instructions<T>,
    verifier: &Address,
) -> Result<bool, ProgramError> {
    let next = usize::from(instructions.load_current_index())
        .checked_add(usize::from(STAGED_STEP_INSTRUCTIONS))
        .ok_or(ProgramError::ArithmeticOverflow)?;
    if next >= instructions.num_instructions() {
        return Ok(true);
    }

    let later = instructions.load_instruction_at(next)?;
    let begins_step =
        later.get_program_id() == verifier && later.get_instruction_data().first() == Some(&BEGIN_FLOW_STEP);

    Ok(!begins_step)
}
