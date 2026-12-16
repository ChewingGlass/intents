use anchor_lang::prelude::*;
use intents_spec::registry::scope::GuardReceiptV1;
use intents_spec::registry::vector_identity::{VectorIdentityTail, VECTOR_IDENTITY_TAIL_LEN};
use intents_spec::{Address as SpecAddress, REGISTRY_PROGRAM};
use pinocchio::sysvars::instructions::Instructions;
use vector_signer::VectorAccount;

pub(crate) const VECTOR: Address = Address::new_from_array(crate::CLUSTER.vector().0);

/// The system PDA that signs for `vector`, or an error when the account is not a Vector account.
pub(crate) fn system_wallet(vector: &AccountView, data: &[u8]) -> Result<Address> {
    let header = VectorAccount::load(data)?;
    let seeds = [vector.address().as_ref(), core::slice::from_ref(&header.system_bump)];

    Address::create_program_address(&seeds, &VECTOR).map_err(|_| ProgramError::InvalidAccountData)
}

pub(super) fn authenticate_vector(vector: &AccountView, sysvar: &AccountView, receipt: &GuardReceiptV1) -> Result<()> {
    require!(vector.owned_by(&VECTOR), ProgramError::InvalidAccountData);
    require!(solana_instruction::syscalls::get_stack_height() == 3, ProgramError::InvalidAccountData);
    let data = vector.try_borrow()?;
    let header = VectorAccount::load(&data)?;
    let (key, _) = vector_interface::key_and_added(&data).ok_or(ProgramError::InvalidAccountData)?;
    let tail = key.split_last_chunk::<VECTOR_IDENTITY_TAIL_LEN>().ok_or(ProgramError::InvalidAccountData)?.1;
    let identity = VectorIdentityTail::parse(tail).map_err(|_| ProgramError::InvalidAccountData)?;
    let wallet = system_wallet(vector, &data)?;
    let registry = Address::new_from_array(REGISTRY_PROGRAM.0);
    let derive_own = |seeds: &[&[u8]]| Some(SpecAddress(Address::find_program_address(seeds, &registry).0.to_bytes()));
    let scope = identity.scope.address(&SpecAddress(wallet.to_bytes()), derive_own);
    require!(scope == Ok(receipt.scope), ProgramError::InvalidAccountData);
    require!(wallet.as_ref() == receipt.wallet.0, ProgramError::InvalidAccountData);
    let instructions = Instructions::try_from(sysvar)?;
    let current = instructions.get_instruction_relative(0)?;
    require!(current.get_program_id() == &header.verifier, ProgramError::InvalidAccountData);
    require!(current.get_instruction_account_at(0)?.key == *vector.address(), ProgramError::InvalidAccountData);
    require!(matches!(current.get_instruction_data(), [0 | 0x88, ..]), ProgramError::InvalidAccountData);

    Ok(())
}
