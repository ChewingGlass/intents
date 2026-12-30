//! The bytes of each result, as the views of `intents_spec::builder` read them.

use alloc::vec::Vec;

use bytemuck::bytes_of;
use intents_spec::builder::{
    BuiltHeaderV1, IndexedHeaderV1, IndexedMetaV1, MoreAccountsHeaderV1, PassedAccountIndex, RefusedHeaderV1,
    ResultKind, ResultPointerV1,
};
use intents_spec::wire::{PodU16, PodU32};
use intents_spec::AccountRole;
use pinocchio::address::Address;

use crate::{BuildError, Meta};

/// The built instructions. Each entry of an address that signs at one entry, or that `signing`
/// holds, gets the signer role. It compares the addresses that the builder names, so the staged
/// result and the executed result give the same roles.
pub(crate) struct Section {
    instructions: Vec<SectionInstruction>,
    signing: Vec<Address>,
    pub(crate) count: u8,
}

struct SectionInstruction {
    program: Address,
    accounts: Vec<Meta>,
    data: Vec<u8>,
}

impl Section {
    /// `signing` holds the addresses that sign the intent, which the caller passes.
    pub(crate) fn new(signing: Vec<Address>) -> Self {
        Self { instructions: Vec::new(), signing, count: 0 }
    }

    pub(crate) fn push(&mut self, program: &Address, metas: &[Meta], data: &[u8]) -> Result<(), BuildError> {
        self.count = self.count.checked_add(1).ok_or(BuildError::TooLarge)?;
        self.instructions.push(SectionInstruction { program: *program, accounts: metas.to_vec(), data: data.to_vec() });

        Ok(())
    }

    /// Every program and account that the instructions name, with the rent payer's placeholder.
    pub(crate) fn named(&self) -> impl Iterator<Item = &Address> {
        self.instructions.iter().flat_map(|instruction| {
            core::iter::once(&instruction.program).chain(instruction.accounts.iter().map(Meta::address))
        })
    }

    /// Each instruction with the role of each entry, as both layouts write them. An entry keeps
    /// the rent payer's placeholder.
    fn resolved(&self) -> impl Iterator<Item = ResolvedInstruction<'_>> {
        let entries = self.instructions.iter().flat_map(|instruction| &instruction.accounts);
        let named_signers = entries.filter(|meta| meta.role().signer()).map(Meta::address);
        let signers: Vec<&Address> = named_signers.chain(&self.signing).collect();

        self.instructions.iter().map(move |instruction| {
            let accounts = instruction.accounts.iter().map(|meta| ResolvedMeta {
                address: meta.address(),
                role: meta.role().signed_if(signers.contains(&meta.address())),
            });

            ResolvedInstruction { program: &instruction.program, accounts: accounts.collect(), data: &instruction.data }
        })
    }
}

struct ResolvedInstruction<'s> {
    program: &'s Address,
    accounts: Vec<ResolvedMeta<'s>>,
    data: &'s [u8],
}

struct ResolvedMeta<'s> {
    address: &'s Address,
    role: AccountRole,
}

pub(crate) fn more_accounts(addresses: &[Address]) -> Result<Vec<u8>, BuildError> {
    let header =
        MoreAccountsHeaderV1 { num_addresses: u8::try_from(addresses.len()).map_err(|_| BuildError::TooLarge)? };
    let mut bytes = Vec::with_capacity(addresses.len().saturating_mul(32).saturating_add(1));
    bytes.extend_from_slice(bytes_of(&header));
    addresses.iter().for_each(|address| bytes.extend_from_slice(address.as_ref()));

    Ok(bytes)
}

pub(crate) fn refused(code: &str, message: &str) -> Result<Vec<u8>, BuildError> {
    let header = RefusedHeaderV1 {
        code_len: u8::try_from(code.len()).map_err(|_| BuildError::TooLarge)?,
        message_len: length(message.len())?,
    };

    Ok([bytes_of(&header), code.as_bytes(), message.as_bytes()].concat())
}

/// `BuiltV1`: the outputs, the stated bytes, the inline addresses, then the instructions. An
/// address that `account` finds is its position in the builder instruction's `account_count`
/// accounts. Any other address is inline, after those accounts, once in the order of first use.
pub(crate) fn built(
    section: &Section,
    outputs: &[u8],
    stated: &[u8],
    account: impl Fn(&Address) -> Option<u8>,
    account_count: usize,
) -> Result<Vec<u8>, BuildError> {
    let inline =
        section.named().filter(|address| account(address).is_none()).fold(Vec::new(), |mut inline, address| {
            if !inline.contains(&address) {
                inline.push(address);
            }

            inline
        });
    let index = |address: &Address| -> Result<PassedAccountIndex, BuildError> {
        let position = match account(address) {
            Some(index) => usize::from(index),
            None => inline
                .iter()
                .position(|known| *known == address)
                .and_then(|position| account_count.checked_add(position))
                .ok_or(BuildError::TooLarge)?,
        };

        u8::try_from(position).map(PassedAccountIndex::new).map_err(|_| BuildError::TooLarge)
    };

    let header = BuiltHeaderV1 {
        kind: ResultKind::Built.into(),
        outputs_len: length(outputs.len())?,
        stated_len: length(stated.len())?,
        inline_count: u8::try_from(inline.len()).map_err(|_| BuildError::TooLarge)?,
    };
    let inline_bytes: Vec<u8> = inline.iter().flat_map(|address| address.to_bytes()).collect();
    let mut bytes = [bytes_of(&header), outputs, stated, &inline_bytes, &[section.count]].concat();

    for instruction in section.resolved() {
        let header = IndexedHeaderV1 {
            program: index(instruction.program)?,
            num_accounts: u8::try_from(instruction.accounts.len()).map_err(|_| BuildError::TooLarge)?,
            data_len: length(instruction.data.len())?,
        };
        bytes.extend_from_slice(bytes_of(&header));

        for meta in &instruction.accounts {
            bytes.extend_from_slice(bytes_of(&IndexedMetaV1 { account: index(meta.address)?, role: meta.role.into() }));
        }

        bytes.extend_from_slice(instruction.data);
    }

    Ok(bytes)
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
    fn index(address: &Address) -> Option<u8> {
        match *address {
            PROGRAM => Some(0),
            OWNER => Some(1),
            OTHER => Some(2),
            RENT_PAYER => Some(3),
            _ => None,
        }
    }

    fn roles(section: &Section) -> std::vec::Vec<(u8, AccountRole)> {
        let bytes = built(section, &[], &[], index, 4).unwrap();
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
        let push = |metas: &[Meta]| Section::new(Vec::new()).push(&PROGRAM, metas, &[]);

        assert_eq!(push(&[Meta::writable(&RENT_PAYER)]), Ok(()));
        assert_eq!(push(&[Meta::writable_signer(&RENT_PAYER)]), Ok(()));
        assert_eq!(push(&[Meta::readonly(&PROGRAM), Meta::rent_payer()]), Ok(()));
    }

    #[test]
    fn a_signer_signs_at_each_entry_of_its_address() {
        let mut section = Section::new(Vec::new());
        section.push(&PROGRAM, &[Meta::readonly(&OWNER)], &[]).unwrap();
        section
            .push(&PROGRAM, &[Meta::writable_signer(&OWNER), Meta::writable(&OTHER), Meta::readonly(&OWNER)], &[])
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
        section.push(&PROGRAM, &[Meta::rent_payer(), Meta::readonly(&OWNER)], &[]).unwrap();

        assert_eq!(roles(&section), [(3, AccountRole::WritableSigner), (1, AccountRole::Readonly)]);
    }

    #[test]
    fn a_built_result_names_an_account_by_its_index_and_any_other_address_inline() {
        let mut section = Section::new(Vec::new());
        section.push(&PROGRAM, &[Meta::writable(&OTHER), Meta::rent_payer()], &[12, 0]).unwrap();
        let bytes = built(&section, &[7], &[254], index, 4).unwrap();
        let built = Built::parse(&bytes).unwrap();
        let instruction = { built.instructions }.next().unwrap().unwrap();

        assert_eq!((built.outputs, built.stated), (&[7][..], &[254][..]));
        assert_eq!(instruction.program, PassedAccountIndex::new(0));
        assert_eq!(instruction.data, [12, 0]);
        assert_eq!(bytes.len(), 6 + 1 + 1 + 1 + 4 + 2 * 2 + 2);

        let unknown = Address::new_from_array([8; 32]);
        let mut inline = Section::new(Vec::new());
        inline.push(&unknown, &[Meta::readonly(&unknown), Meta::readonly(&OTHER)], &[]).unwrap();
        let bytes = super::built(&inline, &[], &[], index, 4).unwrap();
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
        let bytes = more_accounts(&addresses).unwrap();
        let pointer = pointer(ResultKind::MoreAccounts, 6, bytes.len()).unwrap();
        let scratch = [bytes.as_slice(), &[0; 64]].concat();

        let Ok(StagedResult::MoreAccounts(requested)) = StagedResult::parse(bytes_of(&pointer), &scratch) else {
            panic!("the result is not a request for accounts");
        };
        assert_eq!(requested, [intents_spec::Address([5; 32])]);

        let refusal = refused("vaultPaused", "the vault is paused").unwrap();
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
        let bytes = [refused("poolUpdateDue", "update the pool first").unwrap(), action.bytes().unwrap()].concat();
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
