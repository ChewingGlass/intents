//! Views of the builder results. Each `parse` checks the whole layout once, so a result that parses
//! has no byte that its fields do not account for.

use super::indexed::{IndexedInstructions, PassedAccountIndex};
use super::stored::{AccountMetaV1, BuiltHeaderV1, ResultKind};
#[cfg(not(target_os = "solana"))]
use super::stored::{
    MoreAccountsHeaderV1, RefusedHeaderV1, ResultPointerV1, RunFirstHeaderV1, RunFirstInputV1, RunFirstValueKind,
};
use crate::invocation::cursor::ByteCursor;
use crate::{AccountRole, Address, SpecError};

/// The result of a builder at stack height 1, which the service's simulation reads from scratch.
#[cfg(not(target_os = "solana"))]
#[derive(Clone)]
pub enum StagedResult<'a> {
    Built(Built<'a>),
    MoreAccounts(&'a [Address]),
    Refused(Refused<'a>),
}

#[cfg(not(target_os = "solana"))]
impl<'a> StagedResult<'a> {
    /// `return_data` holds the `ResultPointerV1`, and `scratch` is the data of the scratch account.
    pub fn parse(return_data: &[u8], scratch: &'a [u8]) -> Result<Self, SpecError> {
        let mut pointer_cursor = ByteCursor::new(return_data, SpecError::Truncated);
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
        }
    }
}

#[cfg(not(target_os = "solana"))]
fn more_accounts(bytes: &[u8]) -> Result<&[Address], SpecError> {
    let mut cursor = ByteCursor::new(bytes, SpecError::Truncated);
    let header: &MoreAccountsHeaderV1 = cursor.fixed()?;
    let addresses = cursor.entries(usize::from(header.num_addresses))?;
    cursor.finish()?;

    Ok(addresses)
}

#[cfg(not(target_os = "solana"))]
#[derive(Clone, Debug)]
pub struct Refused<'a> {
    pub code: &'a [u8],
    pub message: &'a [u8],
    pub run_first: Option<RunFirst<'a>>,
}

/// The action that a refusal names for the person to run first, `times` times.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunFirst<'a> {
    pub interface: &'a [u8],
    pub times: u8,
    pub inputs: alloc::vec::Vec<RunFirstInput<'a>>,
}

#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunFirstInput<'a> {
    pub name: &'a [u8],
    pub value: RunFirstValue<'a>,
}

#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunFirstValue<'a> {
    Address(&'a Address),
    U64(u64),
}

#[cfg(not(target_os = "solana"))]
impl<'a> Refused<'a> {
    /// A refusal, with the run-first action when bytes follow its message.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(bytes, SpecError::Truncated);
        let header: &RefusedHeaderV1 = cursor.fixed()?;
        let code = cursor.take(usize::from(header.code_len))?;
        let message = cursor.take(usize::from(header.message_len.get()))?;
        let rest = cursor.rest();
        let run_first = (!rest.is_empty()).then(|| RunFirst::parse(rest)).transpose()?;

        Ok(Self { code, message, run_first })
    }
}

#[cfg(not(target_os = "solana"))]
impl<'a> RunFirst<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(bytes, SpecError::Truncated);
        let header: &RunFirstHeaderV1 = cursor.fixed()?;
        let interface = cursor.take(usize::from(header.interface_len))?;
        let inputs = (0..header.input_count).map(|_| RunFirstInput::read(&mut cursor)).collect::<Result<_, _>>()?;
        cursor.finish()?;

        Ok(Self { interface, times: header.times, inputs })
    }
}

#[cfg(not(target_os = "solana"))]
impl<'a> RunFirstInput<'a> {
    fn read(cursor: &mut ByteCursor<'a, SpecError>) -> Result<Self, SpecError> {
        let header: &RunFirstInputV1 = cursor.fixed()?;
        let name = cursor.take(usize::from(header.name_len))?;
        let value = match header.kind.get()? {
            RunFirstValueKind::Address => RunFirstValue::Address(cursor.fixed()?),
            RunFirstValueKind::U64 => RunFirstValue::U64(cursor.u64()?),
        };

        Ok(Self { name, value })
    }
}

impl AccountMetaV1 {
    #[inline]
    pub fn role(&self) -> Result<AccountRole, SpecError> {
        self.role.get()
    }
}

/// A parsed `BuiltV1`, the result of a builder: the outputs, the stated bytes, the inline addresses,
/// and the instructions. The caller resolves each index with [`Built::locate`]. `parse` checks every
/// length and role once.
#[derive(Clone, Copy)]
pub struct Built<'a> {
    pub outputs: &'a [u8],
    /// The signing count and the choices that the build records, which the caller states back.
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
    #[inline]
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let mut cursor = ByteCursor::new(bytes, SpecError::Truncated);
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
    use crate::wire::{PodU16, PodU32};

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
        assert_eq!(result.run_first, None);
    }

    #[test]
    fn a_refusal_names_the_action_to_run_first() {
        let header = RefusedHeaderV1 { code_len: 3, message_len: PodU16::new(3) };
        let run_first = RunFirstHeaderV1 { interface_len: 6, input_count: 2, times: 2 };
        let pool = RunFirstInputV1 { name_len: 4, kind: RunFirstValueKind::Address.into() };
        let start = RunFirstInputV1 { name_len: 5, kind: RunFirstValueKind::U64.into() };
        let bytes = [
            bytes_of(&header),
            b"due",
            b"run",
            bytes_of(&run_first),
            b"a/b@^1",
            bytes_of(&pool),
            b"pool",
            &[7; 32],
            bytes_of(&start),
            b"start",
            &5u64.to_le_bytes(),
        ]
        .concat();

        let refused = Refused::parse(&bytes).unwrap();

        let inputs = [
            RunFirstInput { name: b"pool", value: RunFirstValue::Address(&Address([7; 32])) },
            RunFirstInput { name: b"start", value: RunFirstValue::U64(5) },
        ];
        assert_eq!(refused.run_first, Some(RunFirst { interface: b"a/b@^1", times: 2, inputs: inputs.to_vec() }));
        assert!(Refused::parse(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn reads_a_request_for_more_accounts() {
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
