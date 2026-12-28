//! The account types that the accounts structs of the programs name, and the upgradeable loader's
//! account states. The core programs and the builder library share them, so this crate holds no
//! builder code. `intents_builder` exports each item again.

#![no_std]

pub mod account;
pub mod loader;
pub mod stored;

use pinocchio::address::Address;

pub const SYSTEM: Address = Address::new_from_array([0; 32]);

/// SHA-256 through the syscall, which binds a document's name to its id's name hash.
pub struct ProgramHasher;

impl intents_spec::NameHasher for ProgramHasher {
    #[inline]
    fn sha256(parts: &[&[u8]]) -> [u8; 32] {
        solana_sha256_hasher::hashv(parts).to_bytes()
    }
}
