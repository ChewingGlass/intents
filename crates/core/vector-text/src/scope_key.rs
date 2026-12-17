//! The scope keys, hashed with this crate's SHA-256.

use intents_spec::registry::scope_rule::{self, ExactVersion};
use intents_spec::wire::DocumentIdV1;
use intents_spec::{Address, NameHasher};

/// The hash that scope keys use here: the syscall in a program, and `sha2` elsewhere.
pub struct KeyHasher;

impl NameHasher for KeyHasher {
    fn sha256(bytes: &[u8]) -> [u8; 32] {
        solana_sha256_hasher::hash(bytes).to_bytes()
    }
}

pub fn organization_key(publisher: &Address) -> [u8; 32] {
    scope_rule::organization_key::<KeyHasher>(publisher)
}

pub fn interface_key(publisher: &Address, name_hash: &[u8; 32], major: u16) -> [u8; 32] {
    scope_rule::interface_key::<KeyHasher>(publisher, name_hash, major)
}

pub fn implementation_key(publisher: &Address, name_hash: &[u8; 32], version: ExactVersion) -> [u8; 32] {
    scope_rule::implementation_key::<KeyHasher>(publisher, name_hash, version)
}

/// The key of the `wrapper:` rule of the implementation `id`.
pub fn wrapper_key(id: &DocumentIdV1) -> [u8; 32] {
    scope_rule::wrapper_key::<KeyHasher>(id)
}

/// The keys that permit an implementation. See [`scope_rule::candidate_keys`].
pub fn candidate_keys(implementation: &DocumentIdV1, implements: &DocumentIdV1) -> [[u8; 32]; 4] {
    scope_rule::candidate_keys::<KeyHasher>(implementation, implements)
}
