mod begin_flow_step;
mod close_signature_buffer;
mod expand;
mod initialize_pause;
mod open_signature_buffer;
mod set_pause_admin;
mod set_pause_authority;
mod set_paused;
mod verify;
mod write_signature_buffer;

pub use begin_flow_step::*;
pub use close_signature_buffer::*;
pub use expand::*;
pub use initialize_pause::*;
pub use open_signature_buffer::*;
pub use set_pause_admin::*;
pub use set_pause_authority::*;
pub use set_paused::*;
pub use verify::*;
pub use write_signature_buffer::*;

use anchor_lang::prelude::*;
use intents_vector_text::transaction::Transaction;

/// `Verify` and `BeginFlowStep` read the transaction around them, so they refuse a CPI.
pub fn require_top_level() -> Result<()> {
    require!(solana_instruction::syscalls::get_stack_height() == 1, ProgramError::InvalidInstructionData);

    Ok(())
}

/// The data of the running top-level instruction after its tag. Vector reads `Verify` from the
/// instructions sysvar and hashes it, so the verifier reads the same bytes there, in their own layout.
fn own_data<'a>(transaction: &Transaction<'a>, tag: u8) -> Result<&'a [u8]> {
    let instruction = transaction.relative(0)?;
    require!(instruction.program_id() == &crate::ID, ProgramError::InvalidInstructionData);

    match instruction.data() {
        [first, data @ ..] if *first == tag => Ok(data),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}
