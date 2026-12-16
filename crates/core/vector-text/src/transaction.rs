//! A read of the instructions sysvar: the instructions of the running transaction and the index of
//! the current one. The runtime writes the sysvar, so a bad layout is a refusal and never a panic.
//!
//! ```text
//! u16 count, u16 offset per instruction, instructions, u16 current index
//! instruction: u16 account count, (u8 flags, [u8; 32] key) per account, [u8; 32] program,
//!              u16 data length, data
//! ```

use solana_address::Address;
use solana_program_error::ProgramError;

pub const INSTRUCTIONS_SYSVAR: Address = Address::from_str_const("Sysvar1nstructions1111111111111111111111111");

const SIGNER_FLAG: u8 = 0b01;
const WRITABLE_FLAG: u8 = 0b10;
const META_LEN: usize = 33;

/// The sysvar's data. Build it only from the account at [`INSTRUCTIONS_SYSVAR`].
#[derive(Clone, Copy)]
pub struct Transaction<'a> {
    data: &'a [u8],
    count: usize,
    current: usize,
}

impl<'a> Transaction<'a> {
    pub fn read(data: &'a [u8]) -> Result<Self, ProgramError> {
        let count = data.first_chunk().map(|count| u16::from_le_bytes(*count));
        let current = data.last_chunk().map(|current| u16::from_le_bytes(*current));
        let (Some(count), Some(current)) = (count, current) else {
            return Err(ProgramError::InvalidInstructionData);
        };

        Ok(Self { data, count: usize::from(count), current: usize::from(current) })
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn current_index(&self) -> usize {
        self.current
    }

    pub fn at(&self, index: usize) -> Result<Instruction<'a>, ProgramError> {
        let bad = ProgramError::InvalidInstructionData;
        if index >= self.count {
            return Err(bad);
        }

        let at = index.checked_mul(2).and_then(|offset| offset.checked_add(2)).ok_or(bad.clone())?;
        let offset = self.data.get(at..).and_then(<[u8]>::first_chunk).ok_or(bad.clone())?;
        let bytes = self.data.get(usize::from(u16::from_le_bytes(*offset))..).ok_or(bad)?;

        Instruction::read(bytes)
    }

    /// The instruction `offset` places after the current one, or before it when negative.
    pub fn relative(&self, offset: i64) -> Result<Instruction<'a>, ProgramError> {
        let current = i64::try_from(self.current).map_err(|_| ProgramError::InvalidInstructionData)?;
        let index =
            usize::try_from(current.saturating_add(offset)).map_err(|_| ProgramError::InvalidInstructionData)?;

        self.at(index)
    }
}

#[derive(Clone, Copy)]
pub struct Instruction<'a> {
    metas: &'a [[u8; META_LEN]],
    program: &'a Address,
    data: &'a [u8],
}

impl<'a> Instruction<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self, ProgramError> {
        let bad = || ProgramError::InvalidInstructionData;
        let (count, rest) = bytes.split_first_chunk::<2>().ok_or_else(bad)?;
        let metas_len = usize::from(u16::from_le_bytes(*count)).checked_mul(META_LEN).ok_or_else(bad)?;
        let (metas, rest) = rest.split_at_checked(metas_len).ok_or_else(bad)?;
        let (program, rest) = rest.split_first_chunk::<32>().ok_or_else(bad)?;
        let (data_len, rest) = rest.split_first_chunk::<2>().ok_or_else(bad)?;
        let data = rest.get(..usize::from(u16::from_le_bytes(*data_len))).ok_or_else(bad)?;

        Ok(Self { metas: metas.as_chunks().0, program: bytemuck::cast_ref(program), data })
    }

    pub fn program_id(&self) -> &'a Address {
        self.program
    }

    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    pub fn account_count(&self) -> usize {
        self.metas.len()
    }

    pub fn meta(&self, index: usize) -> Result<Meta<'a>, ProgramError> {
        let (flags, key) = self
            .metas
            .get(index)
            .ok_or(ProgramError::InvalidArgument)?
            .split_first()
            .ok_or(ProgramError::InvalidArgument)?;
        let key = key.first_chunk::<32>().ok_or(ProgramError::InvalidArgument)?;

        Ok(Meta { flags: *flags, key: bytemuck::cast_ref(key) })
    }

    pub fn key(&self, index: usize) -> Result<&'a Address, ProgramError> {
        Ok(self.meta(index)?.key)
    }
}

#[derive(Clone, Copy)]
pub struct Meta<'a> {
    flags: u8,
    pub key: &'a Address,
}

impl Meta<'_> {
    pub fn is_signer(&self) -> bool {
        self.flags & SIGNER_FLAG != 0
    }

    pub fn is_writable(&self) -> bool {
        self.flags & WRITABLE_FLAG != 0
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    fn instruction(program: u8, metas: &[(u8, u8)], data: &[u8]) -> Vec<u8> {
        let count = u16::try_from(metas.len()).unwrap_or_default().to_le_bytes();
        let metas = metas.iter().flat_map(|(flags, key)| [&[*flags][..], &[*key; 32]].concat());
        let len = u16::try_from(data.len()).unwrap_or_default().to_le_bytes();

        [&count[..], &metas.collect::<Vec<_>>(), &[program; 32], &len, data].concat()
    }

    fn sysvar(instructions: &[Vec<u8>], current: u16) -> Vec<u8> {
        let header_len = instructions.len().saturating_mul(2).saturating_add(2);
        let offsets = instructions.iter().scan(header_len, |at, ix| {
            let offset = u16::try_from(*at).unwrap_or_default();
            *at = at.saturating_add(ix.len());
            Some(offset.to_le_bytes())
        });

        let count = u16::try_from(instructions.len()).unwrap_or_default().to_le_bytes();

        [&count[..], &offsets.flatten().collect::<Vec<_>>(), &instructions.concat(), &current.to_le_bytes()].concat()
    }

    #[test]
    fn reads_each_instruction_and_the_current_index() -> Result<(), ProgramError> {
        let data = sysvar(&[instruction(1, &[(3, 7)], &[9, 9]), instruction(2, &[], &[])], 1);
        let transaction = Transaction::read(&data)?;
        let first = transaction.relative(-1)?;

        assert_eq!((transaction.len(), transaction.current_index()), (2, 1));
        assert_eq!((first.program_id(), first.data()), (&Address::new_from_array([1; 32]), &[9, 9][..]));
        assert!(first.meta(0)?.is_signer() && first.meta(0)?.is_writable());
        assert_eq!(first.key(0)?, &Address::new_from_array([7; 32]));
        assert_eq!(first.meta(1).err(), Some(ProgramError::InvalidArgument));
        assert_eq!(transaction.relative(1).err(), Some(ProgramError::InvalidInstructionData));
        assert_eq!(transaction.relative(-2).err(), Some(ProgramError::InvalidInstructionData));

        Ok(())
    }

    #[test]
    fn the_sysvar_address_is_pinned() {
        assert_eq!(
            INSTRUCTIONS_SYSVAR.to_bytes(),
            [
                0x06, 0xa7, 0xd5, 0x17, 0x18, 0x7b, 0xd1, 0x66, 0x35, 0xda, 0xd4, 0x04, 0x55, 0xfd, 0xc2, 0xc0, 0xc1,
                0x24, 0xc6, 0x8f, 0x21, 0x56, 0x75, 0xa5, 0xdb, 0xba, 0xcb, 0x5f, 0x08, 0x00, 0x00, 0x00,
            ]
        );
    }
}
