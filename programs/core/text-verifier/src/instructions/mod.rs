mod expand;
mod initialize_pause;
mod verify;

pub use expand::*;
pub use initialize_pause::*;
pub use verify::*;

use anchor_lang::prelude::*;
use intents_vector_text::transaction::Transaction;

#[inline]
pub fn is_top_level() -> bool {
    solana_instruction::syscalls::get_stack_height() == 1
}

/// The data of the running top-level instruction after its tag. Vector reads `Verify` from the
/// instructions sysvar and hashes it, so the verifier reads the same bytes there, in their own layout.
#[inline]
fn own_data<'a>(transaction: &Transaction<'a>, program: &Address, tag: u8) -> Result<&'a [u8]> {
    let instruction = transaction.relative(0)?;
    require!(instruction.program_id() == program, ProgramError::InvalidInstructionData);

    match instruction.data() {
        [first, data @ ..] if *first == tag => Ok(data),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}
