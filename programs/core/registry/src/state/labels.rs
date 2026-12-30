//! `LabelsV2`: a list of addresses with a label and a kind each, in the layout of
//! `intents_spec::registry::labels`. A user's book holds the labels that a signed message may print. An
//! organization's lists only suggest values to UIs.
//!
//! Entries are sorted by address. An add inserts at the entry's place, and a remove moves the later
//! entries down. Adding a kind moves the entries.

use anchor_lang::prelude::*;
use bytemuck::bytes_of;
use intents_builder::account::AddressOnly;
use intents_spec::registry::labels::{
    KindV1, LabelV1, Labels, LabelsHeaderV1, ENTRY_LEN, HEADER_LEN, KIND_LEN, LABELS_DISCRIMINATOR, MAX_LABELS,
};
use intents_spec::wire::{Index, LabelKinds};
use intents_spec::{Address as SpecAddress, SpecError};

use crate::error::RegistryError;
use crate::state::organization::OrganizationV1;
use crate::state::spec_header::{SpecHeader, SpecLayout};
use crate::state::tail::{insert, remove as remove_bytes, tail_offset, TailAccount};

/// The tail holds the kinds, then the entries.
pub type LabelsAccount = TailAccount<SpecHeader<LabelsHeaderV1>>;

const _: () = assert!(tail_offset::<SpecHeader<LabelsHeaderV1>>() == HEADER_LEN);

impl SpecLayout for LabelsHeaderV1 {
    const DISCRIMINATOR: &'static [u8] = &LABELS_DISCRIMINATOR;
    const REFUSAL: RegistryError = RegistryError::WrongAccount;

    fn check(data: &[u8]) -> core::result::Result<(), SpecError> {
        Labels::parse(data).map(drop)
    }
}

#[allow(clippy::disallowed_types, reason = "the authority itself, which any program can own, or an organization")]
pub type LabelsOwner = UncheckedAccount;

/// Whether `authority` may change the lists of `owner`: the owner itself, or the authority of the
/// organization that `owner` is.
pub fn authorizes(owner: &AccountView, authority: &Address) -> Result<bool> {
    if owner.address() == authority {
        return Ok(true);
    }

    Ok(Account::<OrganizationV1>::load(*owner)?.authority == *authority)
}

pub fn list(account: &LabelsAccount) -> Result<Labels<'_>> {
    Labels::new(account, account.as_slice()).map_err(|_| RegistryError::WrongAccount.into())
}

/// Labels `address`, or changes its label. A list holds each label once in any case, so that two
/// addresses never read the same. The log names the taken label or the refused one, because a
/// user's book has no builder to refuse the add before the simulation. `payer` funds the bytes that
/// the list grows by.
pub fn add(account: &mut LabelsAccount, payer: &Signer, address: SpecAddress, label: &str, kind: &str) -> Result<()> {
    let labels = list(account)?;
    if labels.entries.iter().any(|entry| entry.reads_as(label) && entry.address != address) {
        msg!("add_labels: the list holds {:?}, in some case, for another address", label);
        return Err(RegistryError::LabelTaken.into());
    }

    let position = labels.find(&address);
    require!(position.is_ok() || labels.entries.len() < MAX_LABELS, RegistryError::LabelBookFull);

    let kind = match labels.kind_index(kind) {
        Some(kind) => kind,
        None => push_kind(account, payer, kind)?,
    };
    let entry = LabelV1::new(&account.owner, address, kind, label).map_err(|refused| {
        msg!("add_labels: {}", refused);
        RegistryError::BadLabel
    })?;

    match position {
        Ok(position) => *entries_mut(account)?.get_mut(position).ok_or(RegistryError::UnknownLabel)? = entry,
        Err(position) => insert(account, entry_offset(account, position)?, bytes_of(&entry), payer)?,
    }

    Ok(())
}

/// Takes `address` out of the list. The later entries move down, and the rent of 64 bytes goes to
/// `recipient`.
pub fn remove(account: &mut LabelsAccount, recipient: &AddressOnly, address: &SpecAddress) -> Result<()> {
    let position = list(account)?.find(address).map_err(|_| RegistryError::UnknownLabel)?;

    remove_bytes(account, entry_offset(account, position)?, ENTRY_LEN, *recipient.account())
}

fn entry_offset(account: &LabelsAccount, position: usize) -> Result<usize> {
    let entries_len = ENTRY_LEN.checked_mul(position).ok_or(ProgramError::ArithmeticOverflow)?;

    kinds_len(account)?.checked_add(entries_len).ok_or(ProgramError::ArithmeticOverflow)
}

/// Appends a kind after the others. The entries move by one kind's length.
fn push_kind(account: &mut LabelsAccount, payer: &Signer, text: &str) -> Result<Index<LabelKinds>> {
    let kind = KindV1::new(text).map_err(|_| RegistryError::BadLabel)?;
    let position = account.kind_count;
    let kind_count = position.checked_add(1).ok_or(RegistryError::TooManyKinds)?;

    insert(account, kinds_len(account)?, bytes_of(&kind), payer)?;
    account.0.kind_count = kind_count;

    Ok(Index::new(position))
}

fn entries_mut(account: &mut LabelsAccount) -> Result<&mut [LabelV1]> {
    let kinds_len = kinds_len(account)?;

    account
        .as_mut_slice()
        .get_mut(kinds_len..)
        .and_then(|entries| bytemuck::try_cast_slice_mut(entries).ok())
        .ok_or(RegistryError::WrongAccount.into())
}

fn kinds_len(account: &LabelsAccount) -> Result<usize> {
    KIND_LEN.checked_mul(usize::from(account.kind_count)).ok_or(ProgramError::ArithmeticOverflow)
}
