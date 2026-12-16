//! A loosening of a scope that waits for the scope's delay.

use anchor_lang::prelude::*;

pub use intents_spec::registry::scope::SCOPE_CHANGE_SEED;
const VERSION: u8 = 1;

/// `digest` names the change. A second run of the same change at or after `ready_at` applies it. A
/// zero digest marks no change, because no SHA-256 of a change is zero.
#[account]
pub struct ScopeChangeV1 {
    pub version: u8,
    pub reserved: [u8; 7],
    pub digest: [u8; 32],
    pub ready_at: PodU64,
}

const _: () = assert!(core::mem::size_of::<ScopeChangeV1>() == 48);
const _: () = assert!(core::mem::align_of::<ScopeChangeV1>() == 1);
const _: () = assert!(core::mem::offset_of!(ScopeChangeV1, digest) == 8);
const _: () = assert!(core::mem::offset_of!(ScopeChangeV1, ready_at) == 40);

impl ScopeChangeV1 {
    pub fn new(digest: [u8; 32], ready_at: u64) -> Self {
        Self { version: VERSION, reserved: [0; 7], digest, ready_at: PodU64::from(ready_at) }
    }

    pub fn none() -> Self {
        Self::new([0; 32], 0)
    }

    pub fn is_valid(&self) -> bool {
        self.version == VERSION && self.reserved == [0; 7]
    }
}
