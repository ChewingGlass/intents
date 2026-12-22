//! `LabelsV1`: a list of addresses with a label and a kind each, in the layout of
//! `intents_spec::registry::labels`. A user's book holds the labels that a signed message may print. An
//! organization's lists only suggest values to UIs.
//!
//! Entries are not sorted: a reader finds an entry by the index that a hint gives. Adding a kind
//! moves the entries, and removing an entry moves the last entry into its place.

use anchor_lang::prelude::*;
use bytemuck::bytes_of;
use intents_builder::account::AddressOnly;
use intents_spec::registry::labels::{
    label_taken, KindV1, LabelV1, Labels, LabelsHeaderV1, ENTRY_LEN, HEADER_LEN, KIND_LEN, LABELS_DISCRIMINATOR,
};
use intents_spec::wire::{Index, LabelKinds};
use intents_spec::{Address as SpecAddress, SpecError};

use crate::error::RegistryError;
use crate::state::organization::OrganizationV1;
use crate::state::spec_header::{SpecHeader, SpecLayout};
use crate::state::tail::{insert, shrink, tail_offset, TailAccount};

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
    let holders = labels.entries.iter().filter_map(|entry| entry.label().ok().map(|held| (entry.address, held)));
    if label_taken(holders, &address, label) {
        msg!("add_labels: the list holds {:?}, in some case, for another address", label);
        return Err(RegistryError::LabelTaken.into());
    }

    let position = labels.find(&address).map(|(position, _)| usize::from(position));
    let kind = match labels.kind_index(kind) {
        Some(kind) => kind,
        None => push_kind(account, payer, kind)?,
    };
    let entry = LabelV1::new(&account.owner, address, kind, label).map_err(|refused| {
        msg!("add_labels: {}", refused);
        RegistryError::BadLabel
    })?;

    match position {
        Some(position) => *entries_mut(account)?.get_mut(position).ok_or(RegistryError::UnknownLabel)? = entry,
        None => insert(account, account.len(), bytes_of(&entry), payer)?,
    }

    Ok(())
}

/// Takes `address` out of the list. The last entry moves into its place, and the rent of 64 bytes
/// goes to `recipient`.
pub fn remove(account: &mut LabelsAccount, recipient: &AddressOnly, address: &SpecAddress) -> Result<()> {
    let (position, _) = list(account)?.find(address).ok_or(RegistryError::UnknownLabel)?;
    let entries = entries_mut(account)?;
    let last = *entries.last().ok_or(RegistryError::UnknownLabel)?;
    *entries.get_mut(usize::from(position)).ok_or(RegistryError::UnknownLabel)? = last;

    shrink(account, ENTRY_LEN, recipient)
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
