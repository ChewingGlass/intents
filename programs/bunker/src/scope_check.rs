//! The scope check of each execute. The registry reads every implementation from a version account
//! that the execute passes it, because a program reads only the accounts of its instruction. So the
//! bunker checks every implementation version account among the check's accounts: the intent's
//! own, a flow's, each step's, each stated intent's and each witness's. It reads each id from the
//! registry's account, never from the request. A scoped bunker also asks the registry to refuse a
//! witness whose intent output nothing checks when it runs, because the scope then cannot hold
//! the instructions to the intent that the witness names.
//!
//! A `wrapper:` entry for the intent's own implementation skips the stated intent's implementation,
//! because the wrapper checks that intent itself (`sdp_intents_bunker_text`, `wrapper.rs`).

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{candidate_keys, permits, stated_implementation, wrapper_key, ScopeEntry};
use sdp_intents_bunker_wire::VERSION_DOCUMENT_OFFSET;
use sdp_intents_inner_intent::{discriminator, OutputPolicy, REGISTRY};
use sdp_intents_spec::wire::DocumentIdV1;
use sdp_intents_spec::Implementation;

use crate::state::Bunker;
use crate::BunkerError;

/// Refuses the intent unless the scope is open, or an entry permits every implementation version
/// account among `accounts`. An account that names a version only as an input, such as the
/// version that `registry.remove` closes, must also be in the scope. `check` is the data of
/// `begin_inner_intent`, whose accounts `accounts` are. Returns the output policy that the scope
/// needs.
pub(crate) fn check(bunker: &Bunker, check: &[u8], accounts: &[AccountView]) -> Result<OutputPolicy> {
    if !bunker.scope_mode()?.checks_intents() {
        return Ok(OutputPolicy::AnyWitness);
    }

    let entries = bunker.as_slice();
    let wrapped = wrapped_implementation(entries, check, accounts)?;
    let implementation = discriminator(b"account:ImplementationV1");

    accounts.iter().filter(|account| account.owner() == &REGISTRY).try_for_each(|account| {
        let data = account.try_borrow()?;
        if data.get(..8) != Some(implementation.as_slice()) {
            return Ok(());
        }

        let implementation = published(&data)?;
        if Some(implementation.id()) == wrapped.as_ref() {
            return Ok(());
        }

        let candidates = candidate_keys(implementation.id(), implementation.implements());
        require!(permits(entries, &candidates), BunkerError::OutOfScope);

        Ok::<_, Error>(())
    })?;

    Ok(OutputPolicy::CheckedOnly)
}

/// The implementation of the stated intent, when a `wrapper:` entry permits the intent's own
/// implementation. `compact::expand` checked that the fifth and sixth accounts are the registry's
/// interface and implementation version accounts.
fn wrapped_implementation(
    entries: &[ScopeEntry],
    check: &[u8],
    accounts: &[AccountView],
) -> Result<Option<DocumentIdV1>> {
    let [_, _, _, _, interface, implementation, ..] = accounts else {
        return Err(BunkerError::WrongAccount.into());
    };
    let implementation = implementation.try_borrow()?;
    if !permits(entries, &[wrapper_key(published(&implementation)?.id())]) {
        return Ok(None);
    }

    let interface = interface.try_borrow()?;
    let interface = interface.get(VERSION_DOCUMENT_OFFSET..).ok_or(BunkerError::BadData)?;
    let intent = check_intent(check)?;

    stated_implementation(interface, intent).map_err(|_| BunkerError::BadData.into())
}

/// The intent of `begin_inner_intent`'s data: a borsh `Vec<u8>` after the discriminator.
fn check_intent(check: &[u8]) -> Result<&[u8]> {
    let (length, rest) = check.get(8..).and_then(|args| args.split_first_chunk::<4>()).ok_or(BunkerError::BadData)?;
    let length = usize::try_from(u32::from_le_bytes(*length)).map_err(|_| BunkerError::BadData)?;

    rest.get(..length).ok_or(BunkerError::BadData.into())
}

/// The implementation in a registry version account's `data`.
fn published(data: &[u8]) -> Result<Implementation<'_>> {
    let document = data.get(VERSION_DOCUMENT_OFFSET..).ok_or(BunkerError::BadData)?;

    Implementation::parse_published(document).map_err(|_| BunkerError::BadData.into())
}

/// Entries sorted by key, as the bunker keeps them.
pub(crate) fn position(entries: &[ScopeEntry], key: &[u8; 32]) -> core::result::Result<usize, usize> {
    entries.binary_search_by(|entry| entry.key.cmp(key))
}
