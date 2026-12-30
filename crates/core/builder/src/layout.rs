//! The bytes of each result, as the views of `intents_spec::builder` read them. Each result is
//! written once, into the buffer that holds it at the end: scratch, the result account, or the
//! return data.

use alloc::vec::Vec;
use core::borrow::Borrow;

use bytemuck::bytes_of;
use intents_spec::builder::{
    BuiltHeaderV1, IndexedHeaderV1, IndexedMetaV1, MoreAccountsHeaderV1, PassedAccountIndex, RefusedHeaderV1,
    ResultKind, ResultPointerV1,
};
use intents_spec::wire::{PodU16, PodU32};
use intents_spec::AccountRole;
use pinocchio::address::Address;

use crate::{BuildError, Meta};

/// The accounts of the builder instruction, as a result names them.
pub(crate) trait PassedPositions {
    /// The position of `address` among the accounts, or `None` when it is inline.
    fn position(&self, address: &Address) -> Option<u8>;

    /// The count of the accounts, which the first inline address follows.
    fn count(&self) -> usize;
}

/// The built instructions, with each address resolved to its index when the builder adds it. Each
/// entry of an index that signs at one entry, or that `signing` holds, gets the signer role. It
/// compares the indexes of the addresses that the builder names, so the staged result and the
/// executed result give the same roles.
pub(crate) struct Section {
    instructions: Vec<IndexedInstruction>,
    inline: Vec<Address>,
    signing: Vec<PassedAccountIndex>,
    pub(crate) count: u8,
}

struct IndexedInstruction {
    header: IndexedHeaderV1,
    accounts: Vec<IndexedMeta>,
    data: Vec<u8>,
}

#[derive(Clone, Copy)]
struct IndexedMeta {
    account: PassedAccountIndex,
    role: AccountRole,
}

impl Section {
    /// `signing` holds the indexes of the addresses that sign the intent, which the caller passes.
    pub(crate) fn new(signing: Vec<PassedAccountIndex>) -> Self {
        Self { instructions: Vec::new(), inline: Vec::new(), signing, count: 0 }
    }

    /// `metas` reserves the list of accounts at the lower bound of its size.
    pub(crate) fn push<M: Borrow<Meta>>(
        &mut self,
        passed: &impl PassedPositions,
        program: &Address,
        metas: impl IntoIterator<Item = M>,
        data: Vec<u8>,
    ) -> Result<(), BuildError> {
        self.count = self.count.checked_add(1).ok_or(BuildError::TooLarge)?;
        let program = self.index(passed, program)?;
        let metas = metas.into_iter();
        let mut accounts = Vec::with_capacity(metas.size_hint().0);

        for meta in metas {
            let meta = meta.borrow();
            accounts.push(IndexedMeta { account: self.index(passed, meta.address())?, role: meta.role() });
        }

        let header = IndexedHeaderV1 {
            program,
            num_accounts: u8::try_from(accounts.len()).map_err(|_| BuildError::TooLarge)?,
            data_len: length(data.len())?,
        };
        self.instructions.push(IndexedInstruction { header, accounts, data });

        Ok(())
    }

    /// An address that `passed` does not hold is inline, after those accounts, once in the order of
    /// first use.
    fn index(&mut self, passed: &impl PassedPositions, address: &Address) -> Result<PassedAccountIndex, BuildError> {
        let position = match passed.position(address) {
            Some(index) => usize::from(index),
            None => {
                let inline = match self.inline.iter().position(|known| known == address) {
                    Some(inline) => inline,
                    None => {
                        self.inline.push(*address);
                        self.inline.len().saturating_sub(1)
                    }
                };

                passed.count().checked_add(inline).ok_or(BuildError::TooLarge)?
            }
        };

        u8::try_from(position).map(PassedAccountIndex::new).map_err(|_| BuildError::TooLarge)
    }

    /// `BuiltV1`: the outputs, the stated bytes, the inline addresses, then the instructions.
    fn write(&self, outputs: &[u8], stated: &[u8], out: &mut Cursor<'_>) -> Result<(), BuildError> {
        let header = BuiltHeaderV1 {
            kind: ResultKind::Built.into(),
            outputs_len: length(outputs.len())?,
            stated_len: length(stated.len())?,
            inline_count: u8::try_from(self.inline.len()).map_err(|_| BuildError::TooLarge)?,
        };
        out.put(bytes_of(&header))?;
        out.put(outputs)?;
        out.put(stated)?;
        self.inline.iter().try_for_each(|address| out.put(address.as_ref()))?;
        out.put(&[self.count])?;

        let signers: Vec<PassedAccountIndex> = self
            .instructions
            .iter()
            .flat_map(|instruction| &instruction.accounts)
            .filter(|meta| meta.role.signer())
            .map(|meta| meta.account)
            .chain(self.signing.iter().copied())
            .collect();

        for instruction in &self.instructions {
            out.put(bytes_of(&instruction.header))?;

            for meta in &instruction.accounts {
                let role = meta.role.signed_if(signers.contains(&meta.account));
                out.put(bytes_of(&IndexedMetaV1 { account: meta.account, role: role.into() }))?;
            }

            out.put(&instruction.data)?;
        }

        Ok(())
    }
}

/// A result that the build writes, by its kind.
pub(crate) enum Written<'r> {
    Built {
        section: &'r Section,
        outputs: &'r [u8],
        stated: &'r [u8],
    },
    MoreAccounts(&'r [Address]),
    /// `run_first` is the bytes of the action that the refusal names, or empty.
    Refused {
        code: &'r str,
        message: &'r str,
        run_first: &'r [u8],
    },
}

impl Written<'_> {
    pub(crate) fn kind(&self) -> ResultKind {
        match self {
            Self::Built { .. } => ResultKind::Built,
            Self::MoreAccounts(_) => ResultKind::MoreAccounts,
            Self::Refused { .. } => ResultKind::Refused,
        }
    }

    /// Writes the result at the start of `out`, and returns its length. A result longer than `out`
    /// is `TooLarge`.
    pub(crate) fn write(&self, out: &mut [u8]) -> Result<usize, BuildError> {
        let mut cursor = Cursor { bytes: out, len: 0 };

        match self {
            Self::Built { section, outputs, stated } => section.write(outputs, stated, &mut cursor)?,
            Self::MoreAccounts(addresses) => {
                let num_addresses = u8::try_from(addresses.len()).map_err(|_| BuildError::TooLarge)?;
                cursor.put(bytes_of(&MoreAccountsHeaderV1 { num_addresses }))?;
                addresses.iter().try_for_each(|address| cursor.put(address.as_ref()))?;
            }
            Self::Refused { code, message, run_first } => {
                let header = RefusedHeaderV1 {
                    code_len: u8::try_from(code.len()).map_err(|_| BuildError::TooLarge)?,
                    message_len: length(message.len())?,
                };
                cursor.put(bytes_of(&header))?;
                cursor.put(code.as_bytes())?;
                cursor.put(message.as_bytes())?;
                cursor.put(run_first)?;
            }
        }

        Ok(cursor.len)
    }
}

struct Cursor<'b> {
    bytes: &'b mut [u8],
    len: usize,
}

impl Cursor<'_> {
    fn put(&mut self, part: &[u8]) -> Result<(), BuildError> {
        let end = self.len.checked_add(part.len()).ok_or(BuildError::TooLarge)?;
        self.bytes.get_mut(self.len..end).ok_or(BuildError::TooLarge)?.copy_from_slice(part);
        self.len = end;

        Ok(())
    }
}

/// The return data of a staged result, which sits at offset 0 of scratch.
pub(crate) fn pointer(kind: ResultKind, account_index: u8, len: usize) -> Result<ResultPointerV1, BuildError> {
    Ok(ResultPointerV1 {
        kind: kind.into(),
        account_index,
        offset: PodU32::new(0),
        len: PodU32::new(u32::try_from(len).map_err(|_| BuildError::TooLarge)?),
    })
}

fn length(len: usize) -> Result<PodU16, BuildError> {
    u16::try_from(len).map(PodU16::new).map_err(|_| BuildError::TooLarge)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use intents_spec::builder::{Built, BuiltAddress, StagedResult};

    use crate::address::to_spec as spec_address;
    use crate::meta::RENT_PAYER;

    use super::*;

    const PROGRAM: Address = Address::new_from_array([1; 32]);
    const OWNER: Address = Address::new_from_array([2; 32]);
    const OTHER: Address = Address::new_from_array([3; 32]);

    /// `PROGRAM` at 0, `OWNER` at 1, `OTHER` at 2, and the rent payer's slot at 3.
    struct Passed;

    impl PassedPositions for Passed {
        fn position(&self, address: &Address) -> Option<u8> {
            match *address {
                PROGRAM => Some(0),
                OWNER => Some(1),
                OTHER => Some(2),
                RENT_PAYER => Some(3),
                _ => None,
            }
        }

        fn count(&self) -> usize {
            4
        }
    }

    fn written(result: &Written<'_>) -> Vec<u8> {
        let mut bytes = alloc::vec![0; 1_024];
        let len = result.write(&mut bytes).unwrap();
        bytes.truncate(len);

        bytes
    }

    fn built_bytes(section: &Section, outputs: &[u8], stated: &[u8]) -> Vec<u8> {
        written(&Written::Built { section, outputs, stated })
    }

    fn roles(section: &Section) -> std::vec::Vec<(u8, AccountRole)> {
        let bytes = built_bytes(section, &[], &[]);
        let built = Built::parse(&bytes).unwrap();
        let instructions = built.instructions.map(Result::unwrap);

        instructions
            .flat_map(|instruction| {
                instruction
                    .accounts
                    .iter()
                    .map(|meta| (meta.account.of(&[0, 1, 2, 3]).copied().unwrap(), meta.role().unwrap()))
            })
            .collect()
    }

    /// A meta names the rent payer's placeholder at any account and in any role.
    #[test]
    fn a_section_takes_the_rent_payer_at_any_account() {
        let push = |metas: &[Meta]| Section::new(Vec::new()).push(&Passed, &PROGRAM, metas, Vec::new());

        assert_eq!(push(&[Meta::writable(&RENT_PAYER)]), Ok(()));
        assert_eq!(push(&[Meta::writable_signer(&RENT_PAYER)]), Ok(()));
        assert_eq!(push(&[Meta::readonly(&PROGRAM), Meta::rent_payer()]), Ok(()));
    }

    #[test]
    fn a_signer_signs_at_each_entry_of_its_address() {
        let mut section = Section::new(Vec::new());
        section.push(&Passed, &PROGRAM, [Meta::readonly(&OWNER)], Vec::new()).unwrap();
        section
            .push(
                &Passed,
                &PROGRAM,
                [Meta::writable_signer(&OWNER), Meta::writable(&OTHER), Meta::readonly(&OWNER)],
                Vec::new(),
            )
            .unwrap();

        assert_eq!(
            roles(&section),
            [
                (1, AccountRole::ReadonlySigner),
                (1, AccountRole::WritableSigner),
                (2, AccountRole::Writable),
                (1, AccountRole::ReadonlySigner)
            ],
        );
    }

    /// The rent payer's placeholder is its slot, the last account, and does not make the address
    /// that the rent payer holds a signer elsewhere.
    #[test]
    fn the_rent_payer_is_its_slot_and_does_not_sign_where_its_address_is_named() {
        let mut section = Section::new(Vec::new());
        section.push(&Passed, &PROGRAM, [Meta::rent_payer(), Meta::readonly(&OWNER)], Vec::new()).unwrap();

        assert_eq!(roles(&section), [(3, AccountRole::WritableSigner), (1, AccountRole::Readonly)]);
    }

    #[test]
    fn a_built_result_is_these_bytes() {
        let unknown = Address::new_from_array([8; 32]);
        let mut section = Section::new(alloc::vec![PassedAccountIndex::new(2)]);
        let first = [Meta::writable(&OTHER), Meta::rent_payer(), Meta::readonly(&unknown)];
        section.push(&Passed, &PROGRAM, first, alloc::vec![12, 0]).unwrap();
        section.push(&Passed, &unknown, [Meta::signer(&OWNER)], Vec::new()).unwrap();

        let expected =
            [&[1, 1, 0, 1, 0, 1, 7, 254][..], &[8; 32], &[2, 0, 3, 2, 0, 2, 3, 3, 3, 4, 0, 12, 0], &[4, 1, 0, 0, 1, 2]]
                .concat();

        assert_eq!(built_bytes(&section, &[7], &[254]), expected);
    }

    #[test]
    fn a_built_result_names_an_account_by_its_index_and_any_other_address_inline() {
        let mut section = Section::new(Vec::new());
        section.push(&Passed, &PROGRAM, [Meta::writable(&OTHER), Meta::rent_payer()], alloc::vec![12, 0]).unwrap();
        let bytes = built_bytes(&section, &[7], &[254]);
        let built = Built::parse(&bytes).unwrap();
        let instruction = { built.instructions }.next().unwrap().unwrap();

        assert_eq!((built.outputs, built.stated), (&[7][..], &[254][..]));
        assert_eq!(instruction.program, PassedAccountIndex::new(0));
        assert_eq!(instruction.data, [12, 0]);
        assert_eq!(bytes.len(), 6 + 1 + 1 + 1 + 4 + 2 * 2 + 2);

        let unknown = Address::new_from_array([8; 32]);
        let mut inline = Section::new(Vec::new());
        inline.push(&Passed, &unknown, [Meta::readonly(&unknown), Meta::readonly(&OTHER)], Vec::new()).unwrap();
        let bytes = built_bytes(&inline, &[], &[]);
        let built = Built::parse(&bytes).unwrap();
        let instruction = { built.instructions }.next().unwrap().unwrap();
        let accounts = [0u8, 1, 2, 3];

        assert_eq!(built.locate(instruction.program, &accounts), Some(BuiltAddress::Inline(&spec_address(&unknown))));
        assert_eq!(
            built.locate(instruction.accounts[0].account, &accounts),
            Some(BuiltAddress::Inline(&spec_address(&unknown)))
        );
        assert_eq!(built.locate(instruction.accounts[1].account, &accounts), Some(BuiltAddress::Account(&2)));
    }

    #[test]
    fn a_staged_result_follows_its_pointer() {
        let addresses = [Address::new_from_array([5; 32])];
        let bytes = written(&Written::MoreAccounts(&addresses));
        let pointer = pointer(ResultKind::MoreAccounts, 6, bytes.len()).unwrap();
        let scratch = [bytes.as_slice(), &[0; 64]].concat();

        let Ok(StagedResult::MoreAccounts(requested)) = StagedResult::parse(bytes_of(&pointer), &scratch) else {
            panic!("the result is not a request for accounts");
        };
        assert_eq!(requested, [intents_spec::Address([5; 32])]);

        let refusal =
            written(&Written::Refused { code: "vaultPaused", message: "the vault is paused", run_first: &[] });
        let pointer = super::pointer(ResultKind::Refused, 6, refusal.len()).unwrap();
        let Ok(StagedResult::Refused(refused)) = StagedResult::parse(bytes_of(&pointer), &refusal) else {
            panic!("the result is not a refusal");
        };
        assert_eq!(refused.code, b"vaultPaused");
    }

    #[test]
    fn a_refusal_names_its_action_to_run_first() {
        use crate::run_first::{RunFirst, RunFirstValue};

        let pool = Address::new_from_array([7; 32]);
        let inputs = [("pool", RunFirstValue::Address(pool)), ("start", RunFirstValue::U64(20))];
        let action = RunFirst { interface: "solana.org/stake.liquid.update@^1", inputs: &inputs, times: 2 };
        let run_first = action.bytes().unwrap();
        let bytes = written(&Written::Refused {
            code: "poolUpdateDue",
            message: "update the pool first",
            run_first: &run_first,
        });
        let pointer = pointer(ResultKind::Refused, 6, bytes.len()).unwrap();

        let Ok(StagedResult::Refused(refused)) = StagedResult::parse(bytes_of(&pointer), &bytes) else {
            panic!("the result is not a refusal");
        };
        let run_first = refused.run_first.unwrap();
        assert_eq!(run_first.interface, b"solana.org/stake.liquid.update@^1");
        assert_eq!(run_first.times, 2);
        assert_eq!(run_first.inputs.len(), 2);
        assert_eq!(
            run_first.inputs[0].value,
            intents_spec::builder::RunFirstValue::Address(&intents_spec::Address([7; 32]))
        );
        assert_eq!(run_first.inputs[1].value, intents_spec::builder::RunFirstValue::U64(20));
    }
}
