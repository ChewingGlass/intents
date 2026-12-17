//! A static recipe: the engine builds the instructions, and each one must equal the span's
//! instruction at its place: the program, each account, and the data, byte for byte. At the top
//! level each account's role must be its role in the transaction, as [`super::roles`] checks it.
//! Elsewhere each role must equal the built one, or add the signer role to an address that a signer
//! account of the recipe names. A Vector passthrough signs each entry of such an address.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_engine::{Chain, Recipe};
use intents_guards::Meta;
use intents_spec::AccountRole;

use crate::error::RegistryError;
use crate::verify::refused;
use crate::verify::span::{SpanInstruction, SpanKind};

/// The number of instructions that the recipe builds.
pub fn count(recipe: &Recipe<'_>) -> Result<usize> {
    Ok(recipe.implementation().instructions().map_err(|error| refused(error.into()))?.len())
}

/// The output addresses that the implementation binds, in borsh.
pub fn outputs(recipe: &Recipe<'_>) -> Result<Vec<u8>> {
    let count = recipe.interface().outputs().map_err(|error| refused(error.into()))?.len();

    (0u8..)
        .take(count)
        .map(intents_spec::Index::new)
        .map(|output| recipe.output_address(output).map(|address| address.0).map_err(refused))
        .collect::<Result<Vec<_>>>()
        .map(|addresses| addresses.concat())
}

/// Builds the implementation's instructions once, and compares each with the span's instruction at
/// its place. Returns each account of the built instructions with its built role, in order.
pub fn compare<C: Chain>(
    recipe: &Recipe<'_>,
    chain: &C,
    span: &[SpanInstruction<'_>],
    kind: SpanKind<'_>,
) -> Result<Vec<Meta>> {
    require!(count(recipe)? == span.len(), RegistryError::WrongSegmentLayout);

    let compares_roles = kind.compares_roles();
    let mut named = Vec::new();

    recipe.instructions(chain).map_err(refused)?.zip(span).try_for_each(|(expected, actual)| {
        let expected = expected.map_err(refused)?;
        require!(actual.program == *expected.program, RegistryError::WrongInstruction);
        require!(actual.accounts.len() == expected.accounts_len(), RegistryError::WrongInstruction);

        expected.accounts().zip(&actual.accounts).try_for_each(|(account, meta)| {
            let account = account.map_err(refused)?;
            require!(meta.address == *account.address, RegistryError::WrongInstruction);
            let role_matches = !compares_roles
                || meta.role == account.role
                || (meta.role == account.role.union(AccountRole::ReadonlySigner)
                    && expected.names_signer(account.address).map_err(refused)?);

            require!(role_matches, RegistryError::WrongInstruction);

            named.push(Meta { address: *account.address, role: account.role });

            Ok::<(), anchor_lang::Error>(())
        })?;

        let end = expected.data().try_fold(0usize, |offset, segment| {
            let segment = segment.map_err(refused)?;
            let bytes = segment.as_slice();
            let end = offset.checked_add(bytes.len()).ok_or(ProgramError::ArithmeticOverflow)?;
            require!(actual.data.get(offset..end) == Some(bytes), RegistryError::WrongInstruction);

            Ok::<usize, anchor_lang::Error>(end)
        })?;
        require!(end == actual.data.len(), RegistryError::WrongInstruction);

        Ok::<(), anchor_lang::Error>(())
    })?;

    Ok(named)
}
