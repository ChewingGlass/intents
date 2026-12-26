mod expand;
mod initialize_pause;
mod verify;

pub use expand::*;
pub use initialize_pause::*;
pub use verify::*;

use anchor_lang::prelude::*;
use intents_vector_text::transaction::Transaction;

/// The data of the running top-level instruction after its tag. Vector reads `Verify` from the
/// instructions sysvar and hashes it, so the verifier reads the same bytes there, in their own layout.
/// A CPI of the verifier fails here or never runs. The top-level instruction must be the verifier,
/// which calls only the registry and the System program, and the runtime refuses a call back into it.
#[inline]
fn own_data<'a>(transaction: &Transaction<'a>, program: &Address, tag: u8) -> Result<&'a [u8]> {
    let instruction = transaction.relative(0)?;
    require!(instruction.program_id() == program, ProgramError::InvalidInstructionData);

    match instruction.data() {
        [first, data @ ..] if *first == tag => Ok(data),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    const VERIFIER: Address = Address::new_from_array([1; 32]);

    /// An instructions sysvar of one instruction with no account, which runs now.
    fn sysvar(program: &Address, data: &[u8]) -> Vec<u8> {
        let data_len = u16::try_from(data.len()).unwrap().to_le_bytes();
        let instruction = [&0u16.to_le_bytes()[..], program.as_ref(), &data_len, data].concat();

        [&1u16.to_le_bytes()[..], &4u16.to_le_bytes(), &instruction, &0u16.to_le_bytes()].concat()
    }

    #[test]
    fn only_a_top_level_instruction_of_the_verifier_with_its_tag_has_own_data() {
        let read = |sysvar: &[u8]| own_data(&Transaction::read(sysvar).unwrap(), &VERIFIER, 0).map(<[u8]>::to_vec);
        let refused = Err(ProgramError::InvalidInstructionData);

        assert_eq!(read(&sysvar(&VERIFIER, &[0, 7])), Ok(alloc::vec![7]));
        assert_eq!(read(&sysvar(&VERIFIER, &[1, 7])), refused);
        assert_eq!(read(&sysvar(&Address::new_from_array([2; 32]), &[0, 7])), refused);
    }
}
