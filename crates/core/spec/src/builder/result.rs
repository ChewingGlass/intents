//! Views of the builder results. Each `parse` checks the whole layout once, so a result that parses
//! has no byte that its fields do not account for.

use super::indexed::{IndexedInstructions, PassedAccountIndex};
use super::stored::{AccountMetaV1, BuiltHeaderV1, HashedReadyV1, InstructionHeaderV1, ResultKind};
#[cfg(not(target_os = "solana"))]
use super::stored::{MoreAccountsHeaderV1, RefusedHeaderV1, ResultPointerV1};
use crate::wire::region::Cursor;
use crate::{AccountRole, Address, SpecError};

/// The result of a builder at stack height 1, which the service's simulation reads from scratch.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy)]
pub enum StagedResult<'a> {
    Built(Built<'a>),
    MoreAccounts(&'a [Address]),
    Refused(Refused<'a>),
}

#[cfg(not(target_os = "solana"))]
impl<'a> StagedResult<'a> {
    /// `return_data` holds the `ResultPointerV1`, and `scratch` is the data of the scratch account.
    pub fn parse(return_data: &[u8], scratch: &'a [u8]) -> Result<Self, SpecError> {
        let mut pointer_cursor = Cursor::new(return_data);
        let pointer: &ResultPointerV1 = pointer_cursor.fixed()?;
        pointer_cursor.finish()?;

        let offset = usize::try_from(pointer.offset.get()).map_err(|_| SpecError::OutOfBounds)?;
        let len = usize::try_from(pointer.len.get()).map_err(|_| SpecError::OutOfBounds)?;
        let end = offset.checked_add(len).ok_or(SpecError::OutOfBounds)?;
        let bytes = scratch.get(offset..end).ok_or(SpecError::OutOfBounds)?;

        match pointer.kind.get()? {
            ResultKind::Built => Built::parse(bytes).map(Self::Built),
            ResultKind::MoreAccounts => more_accounts(bytes).map(Self::MoreAccounts),
            ResultKind::Refused => Refused::parse(bytes).map(Self::Refused),
            ResultKind::HashedReady => Err(SpecError::WrongKind),
        }
    }
}

#[cfg(not(target_os = "solana"))]
fn more_accounts(bytes: &[u8]) -> Result<&[Address], SpecError> {
    let mut cursor = Cursor::new(bytes);
    let header: &MoreAccountsHeaderV1 = cursor.fixed()?;
    let addresses = cursor.entries(usize::from(header.num_addresses))?;
    cursor.finish()?;

    Ok(addresses)
}

#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug)]
pub struct Refused<'a> {
    pub code: &'a [u8],
    pub message: &'a [u8],
}

#[cfg(not(target_os = "solana"))]
impl<'a> Refused<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = Cursor::new(bytes);
        let header: &RefusedHeaderV1 = cursor.fixed()?;
        let code = cursor.take(usize::from(header.code_len))?;
        let message = cursor.take(usize::from(header.message_len.get()))?;
        cursor.finish()?;

        Ok(Self { code, message })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ReadyInstruction<'a> {
    pub program: &'a Address,
    pub accounts: &'a [AccountMetaV1],
    pub data: &'a [u8],
}

impl AccountMetaV1 {
    pub fn role(&self) -> Result<AccountRole, SpecError> {
        self.role.get()
    }
}

/// The instructions of an instruction section, in order. After an error it yields nothing more.
#[derive(Clone, Copy)]
pub struct ReadyInstructions<'a> {
    cursor: Cursor<'a>,
    remaining: Remaining,
}

#[derive(Clone, Copy)]
enum Remaining {
    Count(u8),
    UntilEnd,
}

impl<'a> ReadyInstructions<'a> {
    pub fn new(section: &'a [u8], num_instructions: u8) -> Self {
        Self { cursor: Cursor::new(section), remaining: Remaining::Count(num_instructions) }
    }

    /// The instructions of a section that holds no count: each instruction to the end of the bytes.
    pub fn until_end(section: &'a [u8]) -> Self {
        Self { cursor: Cursor::new(section), remaining: Remaining::UntilEnd }
    }

    /// Reads every instruction, and checks that the section holds nothing after the last one.
    pub fn end(mut self) -> Result<(), SpecError> {
        self.try_for_each(|instruction| instruction.map(|_| ()))?;

        self.cursor.finish()
    }

    fn read(&mut self) -> Result<ReadyInstruction<'a>, SpecError> {
        let header: &InstructionHeaderV1 = self.cursor.fixed()?;
        let accounts = self.cursor.entries(usize::from(header.num_accounts))?;
        let data = self.cursor.take(usize::from(header.data_len.get()))?;

        Ok(ReadyInstruction { program: &header.program, accounts, data })
    }
}

impl<'a> Iterator for ReadyInstructions<'a> {
    type Item = Result<ReadyInstruction<'a>, SpecError>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.remaining {
            Remaining::Count(count) => self.remaining = Remaining::Count(count.checked_sub(1)?),
            Remaining::UntilEnd if self.cursor.rest().is_empty() => return None,
            Remaining::UntilEnd => {}
        }

        let instruction = self.read();

        if instruction.is_err() {
            self.remaining = Remaining::Count(0);
        }

        Some(instruction)
    }
}

/// The return data of a builder under CPI whose `BuiltV1` does not fit.
#[derive(Clone, Copy)]
pub struct HashedReady<'a> {
    pub fixed: &'a HashedReadyV1,
    pub signers: &'a [Address],
    pub outputs: &'a [u8],
}

impl<'a> HashedReady<'a> {
    pub fn parse(return_data: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = Cursor::new(return_data);
        let fixed: &HashedReadyV1 = cursor.fixed()?;

        if fixed.kind.get()? != ResultKind::HashedReady {
            return Err(SpecError::WrongKind);
        }

        let signers = cursor.entries(usize::from(fixed.num_signers))?;
        let outputs = cursor.take(usize::from(fixed.outputs_len.get()))?;
        cursor.finish()?;

        Ok(Self { fixed, signers, outputs })
    }
}

/// A parsed `BuiltV1`, the result of a builder: the outputs, the stated bytes, the inline addresses,
/// and the instructions. The caller resolves each index with [`Built::locate`]. `parse` checks every
/// length and role once.
#[derive(Clone, Copy)]
pub struct Built<'a> {
    pub outputs: &'a [u8],
    /// The bumps and the choices that the build records, which the caller states back.
    pub stated: &'a [u8],
    inline: &'a [Address],
    pub instructions: IndexedInstructions<'a>,
}

/// Where an index of a [`Built`] points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltAddress<'v, 'a, T> {
    /// An account of the builder instruction.
    Account(&'v T),
    Inline(&'a Address),
}

impl<'a> Built<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = Cursor::new(bytes);
        let header: &BuiltHeaderV1 = cursor.fixed()?;

        if header.kind.get()? != ResultKind::Built {
            return Err(SpecError::WrongKind);
        }

        let outputs = cursor.take(usize::from(header.outputs_len.get()))?;
        let stated = cursor.take(usize::from(header.stated_len.get()))?;
        let inline = cursor.entries(usize::from(header.inline_count))?;

        Ok(Self { outputs, stated, inline, instructions: IndexedInstructions::parse(cursor.rest())? })
    }

    /// The account or the inline address at `index`, where `accounts` are the builder instruction's.
    pub fn locate<'v, T>(&self, index: PassedAccountIndex, accounts: &'v [T]) -> Option<BuiltAddress<'v, 'a, T>> {
        match index.of(accounts) {
            Some(account) => Some(BuiltAddress::Account(account)),
            None => {
                let inline = index.position().checked_sub(accounts.len())?;

                self.inline.get(inline).map(BuiltAddress::Inline)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bytemuck::bytes_of;

    use super::*;
    use crate::builder::PassedAccountIndex;
    use crate::wire::{Checked, PodU16, PodU32};

    fn instruction(program: u8, accounts: &[(u8, u8)], data: &[u8]) -> Vec<u8> {
        let header = InstructionHeaderV1 {
            program: Address([program; 32]),
            num_accounts: u8::try_from(accounts.len()).unwrap(),
            data_len: PodU16::new(u16::try_from(data.len()).unwrap()),
        };

        let metas = accounts.iter().flat_map(|(address, role)| {
            bytes_of(&AccountMetaV1 { address: Address([*address; 32]), role: Checked::from_bytes([*role]) }).to_vec()
        });

        bytes_of(&header).iter().copied().chain(metas).chain(data.iter().copied()).collect()
    }

    #[test]
    fn reads_a_section_to_its_end() {
        let section = [instruction(1, &[(2, 1), (3, 2)], &[12, 0]), instruction(4, &[], &[1])].concat();
        let first = ReadyInstructions::until_end(&section).next().unwrap().unwrap();

        assert_eq!(first.program, &Address([1; 32]));
        assert_eq!(first.accounts[1].role(), Ok(AccountRole::ReadonlySigner));
        assert_eq!(first.data, [12, 0]);

        let truncated = &section[..section.len() - 1];
        assert_eq!(ReadyInstructions::until_end(&section).filter(Result::is_ok).count(), 2);
        assert_eq!(ReadyInstructions::until_end(truncated).last().unwrap().err(), Some(SpecError::Truncated));
    }

    #[test]
    fn a_staged_result_follows_its_pointer_into_scratch() {
        let header = RefusedHeaderV1 { code_len: 6, message_len: PodU16::new(12) };
        let refused = [bytes_of(&header), b"paused", b"vault paused"].concat();
        let scratch = [&[0u8; 4][..], &refused].concat();
        let pointer = ResultPointerV1 {
            kind: ResultKind::Refused.into(),
            account_index: 5,
            offset: PodU32::new(4),
            len: PodU32::new(u32::try_from(refused.len()).unwrap()),
        };

        let Ok(StagedResult::Refused(result)) = StagedResult::parse(bytes_of(&pointer), &scratch) else {
            panic!("the result is not a refusal");
        };

        assert_eq!(result.code, b"paused");
        assert_eq!(result.message, b"vault paused");
    }

    #[test]
    fn reads_more_accounts_and_a_hashed_result() {
        let more = [&[2u8][..], &[1; 32], &[2; 32]].concat();
        let pointer = ResultPointerV1 {
            kind: ResultKind::MoreAccounts.into(),
            account_index: 0,
            offset: PodU32::new(0),
            len: PodU32::new(65),
        };

        let Ok(StagedResult::MoreAccounts(addresses)) = StagedResult::parse(bytes_of(&pointer), &more) else {
            panic!("the result is not a request for accounts");
        };

        assert_eq!(addresses, [Address([1; 32]), Address([2; 32])]);

        let fixed = HashedReadyV1 {
            kind: ResultKind::HashedReady.into(),
            instructions_hash: [8; 32],
            num_instructions: 2,
            num_signers: 0,
            outputs_len: PodU16::new(1),
        };

        let hashed_bytes = [bytes_of(&fixed), &[4]].concat();
        let hashed = HashedReady::parse(&hashed_bytes).unwrap();
        assert_eq!(hashed.outputs, [4]);
        assert_eq!(hashed.fixed.instructions_hash, [8; 32]);
        assert_eq!(hashed.fixed.num_instructions, 2);
    }

    #[test]
    fn reads_a_built_result_in_place() {
        let header = BuiltHeaderV1 {
            kind: ResultKind::Built.into(),
            outputs_len: PodU16::new(1),
            stated_len: PodU16::new(2),
            inline_count: 1,
        };
        let bytes = [bytes_of(&header), &[4], &[254, 1], &[6; 32], &[1, 2, 1, 1, 0, 0, 3, 9]].concat();
        let built = Built::parse(&bytes).unwrap();
        let instruction = { built.instructions }.next().unwrap().unwrap();

        assert_eq!(built.outputs, [4]);
        assert_eq!(built.stated, [254, 1]);
        assert_eq!(instruction.program, PassedAccountIndex::new(2));
        assert_eq!(instruction.accounts[0].role(), Ok(AccountRole::WritableSigner));
        assert_eq!(instruction.data, [9]);
        assert_eq!(built.locate(instruction.program, &[10, 11]), Some(BuiltAddress::Inline(&Address([6; 32]))));
        assert_eq!(built.locate(instruction.accounts[0].account, &[10, 11]), Some(BuiltAddress::Account(&10)));
        assert_eq!(built.locate(PassedAccountIndex::new(3), &[10, 11]), None);

        assert_eq!(Built::parse(&bytes[..bytes.len() - 1]).err(), Some(SpecError::Truncated));
        assert_eq!(Built::parse(&[bytes.as_slice(), &[0]].concat()).err(), Some(SpecError::LengthMismatch));
    }

    proptest::proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..96)) {
            let _ = Built::parse(&bytes).map(|built| built.instructions.count());
        }
    }
}
