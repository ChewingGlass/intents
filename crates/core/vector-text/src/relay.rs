use core::num::NonZeroU64;

use pinocchio::{error::ProgramError, Address};

use crate::passthrough::Call;
use crate::shape::{account, Shape};

pub const SYSTEM_TRANSFER: [u8; 4] = [2, 0, 0, 0];

pub fn read(
    shape: &Shape<'_>,
    transfer: Call<'_>,
    at: usize,
    wallet: &Address,
    payer: &Address,
) -> Result<NonZeroU64, ProgramError> {
    if transfer.accounts != 2 || shape.operation.num_account_metas() != at.saturating_add(3) {
        return Err(ProgramError::InvalidInstructionData);
    }

    let program = account(&shape.operation, at)?;
    let source = shape.operation.get_instruction_account_at(at.saturating_add(1))?;
    let destination = shape.operation.get_instruction_account_at(at.saturating_add(2))?;
    if *program != Address::default()
        || &source.key != wallet
        || !source.is_writable()
        || &destination.key != payer
        || !destination.is_signer()
        || !destination.is_writable()
    {
        return Err(ProgramError::InvalidInstructionData);
    }

    let (tag, amount) = transfer.data.split_first_chunk().ok_or(ProgramError::InvalidInstructionData)?;
    if tag != &SYSTEM_TRANSFER {
        return Err(ProgramError::InvalidInstructionData);
    }

    let amount = amount.try_into().map_err(|_| ProgramError::InvalidInstructionData)?;

    NonZeroU64::new(u64::from_le_bytes(amount)).ok_or(ProgramError::InvalidInstructionData)
}
