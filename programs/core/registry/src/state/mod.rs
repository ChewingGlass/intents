//! The accounts of the registry. Each one starts with its 8-byte Anchor discriminator.
//!
//! An organization and a buffer header have a fixed size. A version index and a version account
//! have a tail after the fixed part, so the registry reads them in place with its own views. Each
//! view checks the owner, the discriminator, and the length of the tail before it returns.

pub mod buffer;
pub mod builder_deployment;
pub mod config;
pub mod fresh;
pub mod index;
pub mod labels;
pub mod organization;
pub mod scope;
pub mod scope_change;
pub mod scratch;
pub mod spec_header;
pub mod tail;
pub mod validated;
pub mod version;
pub mod wire;

use anchor_lang::accounts::AccountInitialize;
use anchor_lang::prelude::*;
use bytemuck::Pod;
use intents_spec::account_fixed_mut;

use crate::error::RegistryError;
use pinocchio::account::{Ref, RefMut};
use wire::SemverV1;
pub use wire::{semver, stored_version};

pub use intents_spec::registry::{BUFFER_SEED, CONFIG_SEED, INDEX_SEED, ORGANIZATION_SEED};

/// SHA-256 through the syscall, which binds a document's name to its id's name hash.
pub(crate) struct ProgramHasher;

impl intents_spec::NameHasher for ProgramHasher {
    fn sha256(bytes: &[u8]) -> [u8; 32] {
        anchor_lang::sha256(bytes)
    }
}

/// Whether no account exists at the address of `view`.
pub(crate) fn absent(view: &AccountView) -> bool {
    view.data_len() == 0 && view.owned_by(&System::id())
}

/// The account of `view`, created with `space` bytes when it is absent. Anchor's `init_if_needed`
/// refuses an existing account whose size differs from `space`.
pub(crate) fn load_or_create<A: AccountInitialize + AnchorAccount>(
    view: &AccountView,
    payer: &Signer,
    space: usize,
    seeds: &[&[u8]],
) -> Result<A> {
    match absent(view) {
        true => create(view, payer, space, seeds),
        false => A::load_mut(*view),
    }
}

fn create<A: AccountInitialize>(view: &AccountView, payer: &Signer, space: usize, seeds: &[&[u8]]) -> Result<A> {
    A::create_and_initialize(payer.account(), view, space, &crate::ID, &Default::default(), Some(seeds), None)
}

/// The data of an account that the registry owns and that starts with `discriminator`.
pub(crate) fn owned_data<'a>(view: &'a AccountView, discriminator: &[u8]) -> Result<Ref<'a, [u8]>> {
    require!(view.owned_by(&crate::ID), RegistryError::WrongAccount);

    let data = view.try_borrow()?;
    require!(data.get(..discriminator.len()) == Some(discriminator), RegistryError::WrongAccount);

    Ok(data)
}

pub(crate) fn owned_data_mut<'a>(view: &'a mut AccountView, discriminator: &[u8]) -> Result<RefMut<'a, [u8]>> {
    require!(view.owned_by(&crate::ID), RegistryError::WrongAccount);

    let data = view.try_borrow_mut()?;
    require!(data.get(..discriminator.len()) == Some(discriminator), RegistryError::WrongAccount);

    Ok(data)
}

/// The fixed part of a registry account, without the length checks of its layout, because a change
/// resizes the account before it updates the counts.
pub(crate) fn owned_fixed_mut<'a, T: Pod>(view: &'a mut AccountView, discriminator: &[u8]) -> Result<RefMut<'a, T>> {
    RefMut::try_map(owned_data_mut(view, discriminator)?, |data| account_fixed_mut(data).ok_or(()))
        .map_err(|_| RegistryError::WrongAccount.into())
}

/// Writes the discriminator and the fixed part of an account that the registry just created.
pub(crate) fn write_fixed<T: Pod>(data: &mut [u8], discriminator: &[u8], fixed: &T) -> Result<()> {
    data.get_mut(..8).ok_or(RegistryError::WrongAccount)?.copy_from_slice(discriminator);
    *account_fixed_mut(data).ok_or(RegistryError::WrongAccount)? = *fixed;

    Ok(())
}

/// Moves every lamport of a registry account to `recipient`, then closes it.
pub(crate) fn close(view: &mut AccountView, recipient: &mut AccountView) -> Result<()> {
    require!(view.address() != recipient.address(), RegistryError::WrongAccount);

    let lamports = recipient.lamports().checked_add(view.lamports()).ok_or(ProgramError::ArithmeticOverflow)?;
    recipient.set_lamports(lamports);
    view.set_lamports(0);

    view.close()
}

/// Casts to spec's `SemverV1`, because the IDL build stores a copy of it without an order.
pub fn compare_versions(a: &SemverV1, b: &SemverV1) -> core::cmp::Ordering {
    let spec = |version: &SemverV1| bytemuck::cast::<SemverV1, intents_spec::wire::SemverV1>(*version);

    spec(a).cmp(&spec(b))
}

pub fn spec_address(address: &Address) -> intents_spec::Address {
    intents_spec::Address(address.to_bytes())
}
