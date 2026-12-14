//! A compact invocation omits the portable intent header and document IDs.
//! The version accounts supply the IDs. Account references replace matching 32-byte values.
//! Expansion constructs the existing registry check ABI.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

mod accounts;
mod invocation;
mod passed_span;
#[cfg(test)]
mod tests;

pub use invocation::{document_id, Invocation, VersionIds, VERSION_DOCUMENT_OFFSET};
pub use passed_span::{compact_passed_span, PassedSpan};

/// Replaces each 32-byte value of `bytes` that is one of `accounts` with a reference to it. A
/// Squads stored check uses the same form (`sdp_intents_engine::StoredCheck`).
pub fn reference_accounts(bytes: &[u8], accounts: &[sdp_intents_spec::Address]) -> WireResult<alloc::vec::Vec<u8>> {
    accounts::encode(bytes, accounts)
}

/// The bytes that [`reference_accounts`] encoded against `accounts`.
pub fn expand_references(encoded: &[u8], accounts: &[sdp_intents_spec::Address]) -> WireResult<alloc::vec::Vec<u8>> {
    accounts::Chunks::parse(encoded, accounts)?.try_fold(alloc::vec::Vec::new(), |mut bytes, chunk| {
        bytes.extend_from_slice(chunk?);

        Ok(bytes)
    })
}

const MAX_EXPANDED_CHECK: usize = 8192;
const FORMAT_VERSION: u8 = 1;

pub type WireResult<T> = Result<T, sdp_intents_spec::SpecError>;
