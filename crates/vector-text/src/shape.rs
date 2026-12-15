use core::ops::Deref;

use pinocchio::error::ProgramError;
use pinocchio::sysvars::instructions::{Instructions, IntrospectedInstruction, INSTRUCTIONS_ID};
use pinocchio::{Address, ProgramResult};

use crate::error::VectorTextError;
use crate::flow::STAGED_STEP_INSTRUCTIONS;
use crate::passthrough::{ADVANCE, PASSTHROUGH};
use crate::Deployment;

const NO_SLOT_EXPIRY: [u8; 8] = u64::MAX.to_le_bytes();

pub struct Shape<'a> {
    pub operation: IntrospectedInstruction<'a>,
    pub has_lane: bool,
}

impl<'a> Shape<'a> {
    pub fn check<T: Deref<Target = [u8]>>(
        sysvar: &'a Instructions<T>,
        deployment: &Deployment<'_>,
        vector: &Address,
        nonce_or_vector: &Address,
        steps: u8,
    ) -> Result<Self, ProgramError> {
        let has_lane = check_verify_and_advance(sysvar, deployment, vector, nonce_or_vector)?;
        check_other_vector_instructions(sysvar, deployment.vector, vector, steps)?;

        Self::at(sysvar, deployment.vector, vector, has_lane, 2)
    }

    pub fn at<T: Deref<Target = [u8]>>(
        sysvar: &'a Instructions<T>,
        program: &Address,
        vector: &Address,
        has_lane: bool,
        relative: i64,
    ) -> Result<Self, ProgramError> {
        let operation = sysvar.get_instruction_relative(relative)?;
        if operation.get_program_id() != program
            || account(&operation, 0)? != &INSTRUCTIONS_ID
            || account(&operation, 1)? != vector
        {
            return Err(ProgramError::InvalidInstructionData);
        }

        Ok(Self { operation, has_lane })
    }
}

/// A cancel is this `Verify` and its `Advance`. A relayed cancel adds the `Passthrough` right after
/// them, which this answers for the caller to check. No other `Passthrough` names the wallet.
pub fn check_cancel<'a, T: Deref<Target = [u8]>>(
    sysvar: &'a Instructions<T>,
    deployment: &Deployment<'_>,
    vector: &Address,
    nonce_or_vector: &Address,
) -> Result<Option<Shape<'a>>, ProgramError> {
    let has_lane = check_verify_and_advance(sysvar, deployment, vector, nonce_or_vector)?;
    let paid = Shape::at(sysvar, deployment.vector, vector, has_lane, 2).ok();

    check_other_vector_instructions(sysvar, deployment.vector, vector, u8::from(paid.is_some()))
        .map_err(|_| ProgramError::from(VectorTextError::CancelNotAlone))?;

    Ok(paid)
}

/// Answers whether the `Advance` moves a lane rather than the main nonce.
fn check_verify_and_advance<T: Deref<Target = [u8]>>(
    sysvar: &Instructions<T>,
    deployment: &Deployment<'_>,
    vector: &Address,
    nonce_or_vector: &Address,
) -> Result<bool, ProgramError> {
    let current = sysvar.get_instruction_relative(0)?;

    if current.get_program_id() != deployment.verifier || solana_instruction::syscalls::get_stack_height() != 1 {
        return Err(ProgramError::InvalidInstructionData);
    }

    let advance = sysvar.get_instruction_relative(1)?;
    let has_lane = nonce_or_vector != vector;
    check_advance(&advance, deployment.vector, vector, has_lane.then_some(nonce_or_vector))?;

    Ok(has_lane)
}

fn check_advance(
    ix: &IntrospectedInstruction<'_>,
    program: &Address,
    vector: &Address,
    lane: Option<&Address>,
) -> ProgramResult {
    let expected = [vector].into_iter().chain(lane).chain([&INSTRUCTIONS_ID]);
    let [ADVANCE, rest @ ..] = ix.get_instruction_data() else {
        return Err(ProgramError::InvalidInstructionData);
    };

    if ix.get_program_id() != program || rest != NO_SLOT_EXPIRY || ix.num_account_metas() != expected.clone().count() {
        return Err(ProgramError::InvalidInstructionData);
    }

    for (index, address) in expected.enumerate() {
        if account(ix, index)? != address {
            return Err(ProgramError::InvalidInstructionData);
        }
    }

    Ok(())
}

fn check_other_vector_instructions<T: Deref<Target = [u8]>>(
    sysvar: &Instructions<T>,
    program: &Address,
    vector: &Address,
    steps: u8,
) -> ProgramResult {
    let current = usize::from(sysvar.load_current_index());
    let next = current.checked_add(1).ok_or(ProgramError::ArithmeticOverflow)?;
    let passthrough = current.checked_add(2).ok_or(ProgramError::ArithmeticOverflow)?;
    let step_width = usize::from(STAGED_STEP_INSTRUCTIONS);

    let is_operation = |index: usize| {
        index.checked_sub(passthrough).is_some_and(|offset| {
            offset.checked_rem(step_width) == Some(0)
                && offset.checked_div(step_width).is_some_and(|step| step < usize::from(steps))
        })
    };

    for index in (0..sysvar.num_instructions()).filter(|index| *index != next && !is_operation(*index)) {
        let ix = sysvar.load_instruction_at(index)?;

        if ix.get_program_id() != program {
            continue;
        }

        match ix.get_instruction_data() {
            [ADVANCE, ..] => return Err(ProgramError::InvalidInstructionData),
            [PASSTHROUGH, count, ..] => {
                for index in 1..=usize::from(*count) {
                    if account(&ix, index)? == vector {
                        return Err(ProgramError::InvalidInstructionData);
                    }
                }
            }
            _ => {}
        }
    }

    Ok(())
}

pub(crate) fn account<'a>(ix: &'a IntrospectedInstruction<'_>, index: usize) -> Result<&'a Address, ProgramError> {
    Ok(&ix.get_instruction_account_at(index)?.key)
}
