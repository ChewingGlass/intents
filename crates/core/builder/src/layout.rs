//! The bytes of each result, as the views of `intents_spec::builder` read them.

use alloc::vec::Vec;

use bytemuck::bytes_of;
use intents_spec::builder::{
    write_instruction, AccountMetaV1, HashedReadyV1, MoreAccountsHeaderV1, ReadyHeaderV1, RefusedHeaderV1, ResultKind,
    ResultPointerV1, MAX_HASHED_TAIL,
};
use intents_spec::wire::{PodU16, PodU32};
use intents_spec::AccountRole;
use pinocchio::address::Address;

use crate::meta::RENT_PAYER;
use crate::{BuildError, Meta};

/// The instruction section: each `InstructionHeaderV1`, its `AccountMetaV1` entries, and its data.
/// [`Section::bytes`] gives the signer role to each entry of an address that signs at one entry, or
/// that `signing` holds. It compares the addresses that the builder names, so the staged and the
/// hashed sections are equal.
pub(crate) struct Section {
    instructions: Vec<SectionInstruction>,
    rent_payer: Address,
    signing: Vec<Address>,
    pub(crate) count: u8,
}

struct SectionInstruction {
    program: Address,
    accounts: Vec<Meta>,
    data: Vec<u8>,
}

impl Section {
    /// `rent_payer` is the address that the section writes where a meta names the rent payer.
    /// `signing` holds the addresses that sign the intent, which the caller passes.
    pub(crate) fn new(rent_payer: Address, signing: Vec<Address>) -> Self {
        Self { instructions: Vec::new(), rent_payer, signing, count: 0 }
    }

    /// Only a meta that [`Meta::rent_payer`] made names the rent payer, as a writable signer.
    pub(crate) fn push(&mut self, program: &Address, metas: &[Meta], data: &[u8]) -> Result<(), BuildError> {
        metas.iter().filter(|meta| *meta.address() == RENT_PAYER).try_for_each(placed)?;
        self.count = self.count.checked_add(1).ok_or(BuildError::TooLarge)?;
        self.instructions.push(SectionInstruction { program: *program, accounts: metas.to_vec(), data: data.to_vec() });

        Ok(())
    }

    pub(crate) fn bytes(&self) -> Result<Vec<u8>, BuildError> {
        let entries = self.instructions.iter().flat_map(|instruction| &instruction.accounts);
        let named_signers = entries.filter(|meta| meta.role().signer()).map(Meta::address);
        let signers: Vec<&Address> = named_signers.chain(&self.signing).collect();

        self.instructions.iter().try_fold(Vec::new(), |mut bytes, instruction| {
            let accounts = instruction.accounts.iter().map(|meta| {
                let address = match *meta.address() == RENT_PAYER {
                    true => &self.rent_payer,
                    false => meta.address(),
                };
                let role = AccountRole::new(meta.role().writable(), signers.contains(&meta.address()));

                Ok(AccountMetaV1 { address: spec_address(address), role: role.into() })
            });

            write_instruction(
                &mut |piece| bytes.extend_from_slice(piece),
                spec_address(&instruction.program),
                accounts,
                &instruction.data,
                || BuildError::TooLarge,
            )?;

            Ok(bytes)
        })
    }
}

fn placed(meta: &Meta) -> Result<(), BuildError> {
    match meta.places_rent_payer() && meta.role() == AccountRole::WritableSigner {
        true => Ok(()),
        false => Err(BuildError::PayerOutsideFunderSlot),
    }
}

/// `ReadyHeaderV1`, the outputs, no signers, the bumps, then the instruction section.
pub(crate) fn ready(section: &Section, outputs: &[u8], bumps: &[u8]) -> Result<Vec<u8>, BuildError> {
    let header = ReadyHeaderV1 {
        num_instructions: section.count,
        num_signers: 0,
        outputs_len: length(outputs.len())?,
        num_bumps: u8::try_from(bumps.len()).map_err(|_| BuildError::TooLarge)?,
    };

    Ok([bytes_of(&header), outputs, bumps, &section.bytes()?].concat())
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

/// `HashedReadyV1`, then the outputs. The hash covers the instruction section with the rent payer's
/// address, so the caller compares it with the instructions as they are.
pub(crate) fn hashed(section: &Section, outputs: &[u8]) -> Result<Vec<u8>, BuildError> {
    if outputs.len() > MAX_HASHED_TAIL {
        return Err(BuildError::TooLarge);
    }

    let fixed = HashedReadyV1 {
        kind: ResultKind::HashedReady.into(),
        instructions_hash: solana_sha256_hasher::hashv(&[&section.bytes()?]).to_bytes(),
        num_instructions: section.count,
        num_signers: 0,
        outputs_len: length(outputs.len())?,
    };

    Ok([bytes_of(&fixed), outputs].concat())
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

pub(crate) fn spec_address(address: &Address) -> intents_spec::Address {
    intents_spec::Address(address.to_bytes())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use intents_spec::builder::{HashedReady, Ready, StagedResult};

    use super::*;

    fn transfer_section() -> Section {
        let mut section = Section::new(RENT_PAYER, Vec::new());
        let program = Address::new_from_array([1; 32]);
        let metas = [Meta::writable(&Address::new_from_array([2; 32])), Meta::rent_payer()];
        section.push(&program, &metas, &[12, 0]).unwrap();

        section
    }

    #[test]
    fn a_section_writes_the_rent_payer_for_the_placeholder() {
        let rent_payer = Address::new_from_array([9; 32]);
        let mut section = Section::new(rent_payer, Vec::new());
        let owner = Address::new_from_array([2; 32]);
        let metas = [Meta::writable_signer(&owner), Meta::rent_payer(), Meta::writable_signer(&rent_payer)];
        section.push(&Address::new_from_array([1; 32]), &metas, &[]).unwrap();

        let ready_bytes = ready(&section, &[], &[]).unwrap();
        let ready = Ready::parse(&ready_bytes).unwrap();
        let instruction = ready.instructions().next().unwrap().unwrap();
        let addresses: std::vec::Vec<[u8; 32]> = instruction.accounts.iter().map(|meta| meta.address.0).collect();

        assert_eq!(addresses, [[2; 32], [9; 32], [9; 32]]);
    }

    /// A meta that names the rent payer's placeholder is refused unless `Meta::rent_payer` made it,
    /// so a builder cannot copy the placeholder from a stored message or from instruction data.
    #[test]
    fn a_section_refuses_the_rent_payer_that_no_builder_placed() {
        let program = Address::new_from_array([1; 32]);
        let push =
            |metas: &[Meta]| Section::new(Address::new_from_array([9; 32]), Vec::new()).push(&program, metas, &[]);

        assert_eq!(push(&[Meta::writable(&RENT_PAYER)]), Err(BuildError::PayerOutsideFunderSlot));
        assert_eq!(push(&[Meta::writable_signer(&RENT_PAYER)]), Err(BuildError::PayerOutsideFunderSlot));
        assert_eq!(push(&[Meta::readonly(&program), Meta::rent_payer()]), Ok(()));
    }

    fn roles(section: &Section) -> std::vec::Vec<AccountRole> {
        let bytes = ready(section, &[], &[]).unwrap();
        let ready = Ready::parse(&bytes).unwrap();
        let instructions = ready.instructions().map(Result::unwrap);

        instructions.flat_map(|instruction| instruction.accounts.iter().map(|meta| meta.role().unwrap())).collect()
    }

    #[test]
    fn a_signer_signs_at_each_entry_of_its_address() {
        let program = Address::new_from_array([1; 32]);
        let signer = Address::new_from_array([2; 32]);
        let other = Address::new_from_array([3; 32]);
        let mut section = Section::new(RENT_PAYER, Vec::new());
        section.push(&program, &[Meta::readonly(&signer)], &[]).unwrap();
        section
            .push(&program, &[Meta::writable_signer(&signer), Meta::writable(&other), Meta::readonly(&signer)], &[])
            .unwrap();

        assert_eq!(
            roles(&section),
            [
                AccountRole::ReadonlySigner,
                AccountRole::WritableSigner,
                AccountRole::Writable,
                AccountRole::ReadonlySigner
            ],
        );
    }

    /// The rent payer's placeholder does not make its address a signer elsewhere. A staged section
    /// cannot know that address, so the hashed section must not raise it either.
    #[test]
    fn the_rent_payer_does_not_sign_where_its_address_is_named() {
        let rent_payer = Address::new_from_array([9; 32]);
        let mut section = Section::new(rent_payer, Vec::new());
        section
            .push(&Address::new_from_array([1; 32]), &[Meta::rent_payer(), Meta::readonly(&rent_payer)], &[])
            .unwrap();

        assert_eq!(roles(&section), [AccountRole::WritableSigner, AccountRole::Readonly]);
    }

    #[test]
    fn a_ready_result_parses_with_the_spec_view() {
        let bytes = ready(&transfer_section(), &[7; 32], &[255, 253]).unwrap();
        let ready = Ready::parse(&bytes).unwrap();
        let instruction = ready.instructions().next().unwrap().unwrap();

        assert_eq!(ready.outputs(), [7; 32]);
        assert_eq!(ready.bumps(), [255, 253]);
        assert_eq!(instruction.program.0, [1; 32]);
        assert_eq!(instruction.accounts[1].address.0, RENT_PAYER.to_bytes());
        assert_eq!(instruction.accounts[1].role(), Ok(AccountRole::WritableSigner));
        assert_eq!(instruction.data, [12, 0]);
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
    fn a_hashed_result_hashes_the_section_that_ready_holds() {
        let section = transfer_section();
        let hashed_bytes = hashed(&section, &[]).unwrap();
        let ready_bytes = ready(&section, &[], &[]).unwrap();

        let hashed = HashedReady::parse(&hashed_bytes).unwrap();
        let ready = Ready::parse(&ready_bytes).unwrap();
        let expected = solana_sha256_hasher::hashv(&[ready.instruction_section()]).to_bytes();

        assert_eq!(hashed.fixed.instructions_hash, expected);
        assert!(super::hashed(&section, &[0; 989]).is_err());
    }
}
