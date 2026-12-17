//! The shape of a Vector transaction around `Verify`: the `Advance` right after it, the
//! `Passthrough` of each span, and no other instruction of Vector that names the wallet.

use solana_address::Address;
use solana_program_error::ProgramError;

use crate::error::VectorTextError;
use crate::flow::STAGED_STEP_INSTRUCTIONS;
use crate::transaction::{Instruction, Transaction, INSTRUCTIONS_SYSVAR};
use crate::vector::{ADVANCE, PASSTHROUGH};
use crate::Deployment;

const NO_SLOT_EXPIRY: [u8; 8] = u64::MAX.to_le_bytes();

/// The `Passthrough` that runs a span as the wallet, and whether the text moves a lane.
pub struct Shape<'a> {
    pub operation: Instruction<'a>,
    pub has_lane: bool,
}

impl<'a> Shape<'a> {
    /// The shape of the transaction of an intent with `steps` spans. The caller checks that `Verify`
    /// runs at the top level.
    pub fn check(
        transaction: &Transaction<'a>,
        deployment: &Deployment<'_>,
        vector: &Address,
        nonce_or_vector: &Address,
        steps: u8,
    ) -> Result<Self, ProgramError> {
        let has_lane = check_verify_and_advance(transaction, deployment, vector, nonce_or_vector)?;
        check_other_vector_instructions(transaction, deployment.vector, vector, steps)?;

        Self::at(transaction, deployment.vector, vector, has_lane, 2)
    }

    pub fn at(
        transaction: &Transaction<'a>,
        program: &Address,
        vector: &Address,
        has_lane: bool,
        relative: i64,
    ) -> Result<Self, ProgramError> {
        let operation = transaction.relative(relative)?;
        if operation.program_id() != program || operation.key(0)? != &INSTRUCTIONS_SYSVAR || operation.key(1)? != vector
        {
            return Err(ProgramError::InvalidInstructionData);
        }

        Ok(Self { operation, has_lane })
    }

    /// A cancel is this `Verify` and its `Advance`. A relayed cancel adds the `Passthrough` right after
    /// them, which this answers for the caller to check. No other `Passthrough` names the wallet.
    pub fn check_cancel(
        transaction: &Transaction<'a>,
        deployment: &Deployment<'_>,
        vector: &Address,
        nonce_or_vector: &Address,
    ) -> Result<Option<Self>, ProgramError> {
        let has_lane = check_verify_and_advance(transaction, deployment, vector, nonce_or_vector)?;
        let paid = Self::at(transaction, deployment.vector, vector, has_lane, 2).ok();

        check_other_vector_instructions(transaction, deployment.vector, vector, u8::from(paid.is_some()))
            .map_err(|_| ProgramError::from(VectorTextError::CancelNotAlone))?;

        Ok(paid)
    }
}

/// Answers whether the `Advance` moves a lane rather than the main nonce.
fn check_verify_and_advance(
    transaction: &Transaction<'_>,
    deployment: &Deployment<'_>,
    vector: &Address,
    nonce_or_vector: &Address,
) -> Result<bool, ProgramError> {
    if transaction.relative(0)?.program_id() != deployment.verifier {
        return Err(ProgramError::InvalidInstructionData);
    }

    let advance = transaction.relative(1)?;
    let has_lane = nonce_or_vector != vector;
    check_advance(&advance, deployment.vector, vector, has_lane.then_some(nonce_or_vector))?;

    Ok(has_lane)
}

fn check_advance(
    advance: &Instruction<'_>,
    program: &Address,
    vector: &Address,
    lane: Option<&Address>,
) -> Result<(), ProgramError> {
    let expected = [vector].into_iter().chain(lane).chain([&INSTRUCTIONS_SYSVAR]);
    let [ADVANCE, rest @ ..] = advance.data() else {
        return Err(ProgramError::InvalidInstructionData);
    };

    if advance.program_id() != program || rest != NO_SLOT_EXPIRY || advance.account_count() != expected.clone().count()
    {
        return Err(ProgramError::InvalidInstructionData);
    }

    for (index, address) in expected.enumerate() {
        if advance.key(index)? != address {
            return Err(ProgramError::InvalidInstructionData);
        }
    }

    Ok(())
}

fn check_other_vector_instructions(
    transaction: &Transaction<'_>,
    program: &Address,
    vector: &Address,
    steps: u8,
) -> Result<(), ProgramError> {
    let current = transaction.current_index();
    let advance = current.checked_add(1).ok_or(ProgramError::ArithmeticOverflow)?;
    let operations = OperationSlots {
        first: current.checked_add(2).ok_or(ProgramError::ArithmeticOverflow)?,
        steps: usize::from(steps),
    };

    (0..transaction.len())
        .filter(|index| *index != advance && !operations.holds(*index))
        .try_for_each(|index| check_other_instruction(&transaction.at(index)?, program, vector))
}

/// The positions of the `Passthrough` of each span: one at the start of each staged step.
struct OperationSlots {
    first: usize,
    steps: usize,
}

impl OperationSlots {
    fn holds(&self, index: usize) -> bool {
        let width = usize::from(STAGED_STEP_INSTRUCTIONS);

        index.checked_sub(self.first).is_some_and(|offset| {
            offset.checked_rem(width) == Some(0) && offset.checked_div(width).is_some_and(|step| step < self.steps)
        })
    }
}

/// Another instruction of Vector may not advance a nonce, and may not pass `vector` through.
fn check_other_instruction(
    instruction: &Instruction<'_>,
    program: &Address,
    vector: &Address,
) -> Result<(), ProgramError> {
    if instruction.program_id() != program {
        return Ok(());
    }

    match instruction.data() {
        [ADVANCE, ..] => Err(ProgramError::InvalidInstructionData),
        [PASSTHROUGH, count, ..] => {
            (1..=usize::from(*count)).try_for_each(|index| match instruction.key(index)? == vector {
                true => Err(ProgramError::InvalidInstructionData),
                false => Ok(()),
            })
        }
        _ => Ok(()),
    }
}
