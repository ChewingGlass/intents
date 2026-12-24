//! The shape of a Vector transaction around `Verify`: the `Advance` right after it, at most one
//! `Passthrough` that runs as the wallet, and no other instruction of Vector that names the wallet.

use solana_address::Address;
use solana_program_error::ProgramError;

use crate::transaction::{Instruction, Transaction, INSTRUCTIONS_SYSVAR};
use crate::vector::{ADVANCE, PASSTHROUGH};
use crate::Deployment;

const NO_SLOT_EXPIRY: [u8; 8] = u64::MAX.to_le_bytes();

/// The `Passthrough` after the `Advance` names the sysvar and the wallet first.
const OPERATION_AT: usize = 2;

/// The `Passthrough` that runs the calls as the wallet, and whether the text moves a lane.
/// [`Shape::check`] is its only constructor.
pub struct Shape<'a> {
    operation: Instruction<'a>,
    has_lane: bool,
}

/// An unpaid cancel, and whether it moves a lane. [`Shape::check_cancel`] is its only constructor.
pub struct CancelShape {
    has_lane: bool,
}

impl CancelShape {
    pub fn has_lane(&self) -> bool {
        self.has_lane
    }
}

impl<'a> Shape<'a> {
    /// The shape of an intent or a relayed cancel. The caller checks that `Verify` runs at the top
    /// level.
    pub fn check(
        transaction: &Transaction<'a>,
        deployment: &Deployment<'_>,
        vector: &Address,
        nonce_or_vector: &Address,
    ) -> Result<Self, ProgramError> {
        let has_lane = check_verify_and_advance(transaction, deployment, vector, nonce_or_vector)?;
        let slot = transaction.current_index().checked_add(OPERATION_AT).ok_or(ProgramError::ArithmeticOverflow)?;
        let operation = transaction.at(slot)?;
        if operation.program_id() != deployment.vector
            || operation.key(0)? != &INSTRUCTIONS_SYSVAR
            || operation.key(1)? != vector
        {
            return Err(ProgramError::InvalidInstructionData);
        }

        check_other_vector_instructions(transaction, deployment.vector, vector, Some(slot))?;

        Ok(Self { operation, has_lane })
    }

    pub(crate) fn operation(&self) -> &Instruction<'a> {
        &self.operation
    }

    pub fn has_lane(&self) -> bool {
        self.has_lane
    }

    /// An unpaid cancel is this `Verify` and its `Advance`. No `Passthrough` names the wallet.
    pub fn check_cancel(
        transaction: &Transaction<'a>,
        deployment: &Deployment<'_>,
        vector: &Address,
        nonce_or_vector: &Address,
    ) -> Result<CancelShape, ProgramError> {
        let has_lane = check_verify_and_advance(transaction, deployment, vector, nonce_or_vector)?;
        check_other_vector_instructions(transaction, deployment.vector, vector, None)?;

        Ok(CancelShape { has_lane })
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
    operation: Option<usize>,
) -> Result<(), ProgramError> {
    let advance = transaction.current_index().checked_add(1).ok_or(ProgramError::ArithmeticOverflow)?;

    (0..transaction.len())
        .filter(|index| *index != advance && Some(*index) != operation)
        .try_for_each(|index| check_other_instruction(&transaction.at(index)?, program, vector))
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
