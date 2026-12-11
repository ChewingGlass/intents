//! The scope entries of a bunker's slab, as `widen_scope` and `narrow_scope` change them. The entries
//! stay sorted by key. The admin authority pays the rent of added entries and gets back the rent of
//! removed ones, so the relayer never pays.

use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::system_program::{self, Transfer};
use sdp_intents_bunker_text::{organization_name_hash, ScopeEntry, ScopeError, ScopeRule, DEFAULT_SCOPE_ORGANIZATIONS};
use sdp_intents_inner_intent::REGISTRY;
use sdp_intents_spec::{registry::ORGANIZATION_SEED, Address as SpecAddress};

use crate::scope_check::position;
use crate::state::Bunker;
use crate::BunkerError;

pub(crate) fn initial() -> Result<[ScopeEntry; DEFAULT_SCOPE_ORGANIZATIONS.len()]> {
    let [admin, foundation, prototype] = DEFAULT_SCOPE_ORGANIZATIONS.map(organization_entry);
    let mut entries = [admin?, foundation?, prototype?];

    entries.sort_unstable_by_key(|entry| entry.key);

    Ok(entries)
}

fn organization_entry(organization: &str) -> Result<ScopeEntry> {
    entry(&ScopeRule::Organization { organization }, &SpecAddress(organization_address(organization).to_bytes()))
}

/// The rules of a change, each with the entry that the bunker stores for it.
pub(crate) struct NamedEntries<'a> {
    pub rules: Vec<ScopeRule<'a>>,
    pub entries: Vec<ScopeEntry>,
}

/// Parses each name, and builds its entry from the organization's registry account. No caller
/// supplies a key, so a key and its name always agree.
pub(crate) fn named(names: &[String]) -> Result<NamedEntries<'_>> {
    let rules = names
        .iter()
        .map(|name| ScopeRule::parse(name).map_err(|_| BunkerError::BadScopeName.into()))
        .collect::<Result<Vec<_>>>()?;
    let mut publishers = Vec::new();
    let entries = rules
        .iter()
        .map(|rule| {
            let publisher = publisher(rule.organization(), &mut publishers);

            entry(rule, &SpecAddress(publisher.to_bytes()))
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(NamedEntries { rules, entries })
}

fn entry(rule: &ScopeRule<'_>, publisher: &SpecAddress) -> Result<ScopeEntry> {
    ScopeEntry::new(rule, publisher).map_err(|error| match error {
        ScopeError::NameTooLong => BunkerError::ScopeNameTooLong.into(),
        ScopeError::BadName | ScopeError::NotCanonical | ScopeError::BadMode => BunkerError::BadScopeName.into(),
    })
}

/// The registry account of `organization`, at `["org", SHA-256 of the organization]`. `publishers`
/// keeps each organization's account, so that a change derives it once.
fn publisher<'a>(organization: &'a str, publishers: &mut Vec<(&'a str, Address)>) -> Address {
    if let Some((_, known)) = publishers.iter().find(|(name, _)| *name == organization) {
        return *known;
    }

    let address = organization_address(organization);
    publishers.push((organization, address));

    address
}

fn organization_address(name: &str) -> Address {
    anchor_lang::find_program_address(&[ORGANIZATION_SEED, &organization_name_hash(name)], &REGISTRY).0
}

/// Inserts each entry at its place by key. The authority pays the rent of the growth by a System
/// transfer, which it signs as the caller's signer.
pub(crate) fn insert(bunker: &mut Bunker, authority: &mut Signer, added: &[ScopeEntry]) -> Result<()> {
    let capacity = bunker.len().checked_add(added.len()).ok_or(BunkerError::ScopeEntryConflict)?;
    bunker.resize_to_capacity(u32::try_from(capacity).map_err(|_| BunkerError::ScopeEntryConflict)?)?;

    let shortfall = bunker.min_lamports()?.saturating_sub(bunker.account().lamports());
    if shortfall > 0 {
        let transfer = Transfer { from: authority.try_cpi_handle_mut()?, to: bunker.try_cpi_handle_mut()? };
        system_program::transfer(CpiContext::new(&system_program::ID, transfer), shortfall)?;
    }

    added.iter().try_for_each(|entry| {
        let at = match position(bunker.as_slice(), &entry.key) {
            Ok(_) => return Err(BunkerError::ScopeEntryConflict.into()),
            Err(at) => at,
        };
        bunker.try_push(*entry)?;
        let tail = bunker.as_mut_slice().get_mut(at..).ok_or(BunkerError::ScopeEntryConflict)?;
        tail.rotate_right(1);

        Ok(())
    })
}

/// Removes each entry and keeps the rest in order. The account shrinks to its entries, and the
/// authority gets back the rent of the shrink.
pub(crate) fn remove(bunker: &mut Bunker, authority: &Signer, removed: &[ScopeEntry]) -> Result<()> {
    removed.iter().try_for_each(|entry| {
        let at = position(bunker.as_slice(), &entry.key).map_err(|_| BunkerError::ScopeEntryConflict)?;
        let tail = bunker.as_mut_slice().get_mut(at..).ok_or(BunkerError::ScopeEntryConflict)?;
        tail.rotate_left(1);
        bunker.pop().ok_or(BunkerError::ScopeEntryConflict)?;

        Ok::<_, Error>(())
    })?;

    bunker.resize_to_capacity(u32::try_from(bunker.len()).map_err(|_| BunkerError::ScopeEntryConflict)?)?;
    let mut authority = *authority.account();

    match bunker.account().lamports() > bunker.min_lamports()? {
        true => Ok(bunker.refund(&mut authority)?),
        false => Ok(()),
    }
}
