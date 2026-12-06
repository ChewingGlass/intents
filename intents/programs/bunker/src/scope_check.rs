//! The scope check of each execute. The registry reads every implementation from a version account
//! that the execute passes it, because a program reads only the accounts of its instruction. So the
//! bunker checks every implementation version account among the check's accounts: the intent's
//! own, a flow's, each step's, each stated intent's and each witness's. It reads each id from the
//! registry's account, never from the request. A scoped bunker also asks the registry to refuse a
//! witness whose intent output nothing checks when it runs, because the scope then cannot hold
//! the instructions to the intent that the witness names.

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{candidate_keys, permits, ScopeEntry};
use sdp_intents_inner_intent::{discriminator, OutputPolicy, REGISTRY};
use sdp_intents_spec::Implementation;

use crate::state::Bunker;
use crate::BunkerError;

/// Refuses the intent unless the scope is open, or an entry permits every implementation version
/// account among `accounts`. An account that names a version only as an input, such as the
/// version that `registry.remove` closes, must also be in the scope. Returns the registry
/// authorization that the scope needs.
pub(crate) fn check(bunker: &Bunker, accounts: &[AccountView]) -> Result<OutputPolicy> {
    if !bunker.scope_mode()?.checks_intents() {
        return Ok(OutputPolicy::AnyWitness);
    }

    let entries = bunker.as_slice();
    let implementation = discriminator(b"account:ImplementationV1");

    accounts.iter().filter(|account| account.owner() == &REGISTRY).try_for_each(|account| {
        let data = account.try_borrow()?;
        if data.get(..8) != Some(implementation.as_slice()) {
            return Ok(());
        }

        require!(permits(entries, &candidates(&data)?), BunkerError::OutOfScope);

        Ok::<_, Error>(())
    })?;

    Ok(OutputPolicy::CheckedOnly)
}

/// The keys that permit the implementation in a registry version account's `data`.
fn candidates(data: &[u8]) -> Result<[[u8; 32]; 3]> {
    let document = data.get(sdp_intents_bunker_wire::VERSION_DOCUMENT_OFFSET..).ok_or(BunkerError::BadData)?;
    let implementation = Implementation::parse_published(document).map_err(|_| BunkerError::BadData)?;

    Ok(candidate_keys(implementation.id(), implementation.implements()))
}

/// Entries sorted by key, as the bunker keeps them.
pub(crate) fn position(entries: &[ScopeEntry], key: &[u8; 32]) -> core::result::Result<usize, usize> {
    entries.binary_search_by(|entry| entry.key.cmp(key))
}
