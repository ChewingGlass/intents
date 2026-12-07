use alloc::vec::Vec;

use anchor_lang::prelude::*;
use pinocchio::cpi::{invoke_signed_with_slice, Seed, Signer};
use pinocchio::instruction::{InstructionAccount, InstructionView};

use crate::error::PrivateEarnError;

const POOL_PAYER: usize = 0;

/// Calls `program` with `accounts` in their order and roles, and signs for the PDA of each seed
/// list in `signers`. An outer signature passes only to the first account, the pool's payer or its
/// authority. A relayer signs the outer transaction, so its key reaches no other account of the
/// pool, such as a deposit's token authority. The runtime gives a signature to every place of an
/// account, so the payer appears once.
pub(crate) fn invoke_signed(
    program: &Address,
    accounts: &[AccountView],
    data: &[u8],
    signers: &[&[&[u8]]],
) -> Result<()> {
    let payer = accounts.first().filter(|view| view.is_signer());
    let repeated = |payer: &AccountView| accounts.iter().skip(1).any(|view| view.address() == payer.address());
    require!(!payer.is_some_and(repeated), PrivateEarnError::WrongAccount);

    let pdas = signers.iter().map(|seeds| create_program_address(seeds, &crate::ID)).collect::<Result<Vec<_>>>()?;
    let metas: Vec<InstructionAccount<'_>> = (0..)
        .zip(accounts)
        .map(|(at, view)| {
            let is_signer = (at == POOL_PAYER && view.is_signer()) || pdas.contains(view.address());

            InstructionAccount::new(view.address(), view.is_writable(), is_signer)
        })
        .collect();
    let instruction = InstructionView { program_id: program, accounts: &metas, data };
    let seeds: Vec<Vec<Seed<'_>>> =
        signers.iter().map(|seeds| seeds.iter().map(|seed| Seed::from(*seed)).collect()).collect();
    let signers: Vec<Signer<'_, '_>> = seeds.iter().map(|seeds| Signer::from(seeds.as_slice())).collect();

    invoke_signed_with_slice(&instruction, accounts, &signers)
}
