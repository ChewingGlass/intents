//! A loosening of a scope that waits for the scope's delay.

use anchor_lang::prelude::*;

pub use intents_spec::registry::scope::SCOPE_CHANGE_SEED;
const VERSION: u8 = 1;

/// `digest` names the change. A zero digest marks no change, because no SHA-256 of a change is zero.
#[account]
pub struct ScopeChangeV1 {
    pub version: u8,
    pub reserved: [u8; 7],
    pub digest: [u8; 32],
    pub recorded_at: PodU64,
}

const _: () = assert!(core::mem::size_of::<ScopeChangeV1>() == 48);
const _: () = assert!(core::mem::align_of::<ScopeChangeV1>() == 1);
const _: () = assert!(core::mem::offset_of!(ScopeChangeV1, digest) == 8);
const _: () = assert!(core::mem::offset_of!(ScopeChangeV1, recorded_at) == 40);

impl ScopeChangeV1 {
    pub fn new(digest: [u8; 32], recorded_at: u64) -> Self {
        Self { version: VERSION, reserved: [0; 7], digest, recorded_at: PodU64::from(recorded_at) }
    }

    pub fn none() -> Self {
        Self::new([0; 32], 0)
    }

    pub fn is_valid(&self) -> bool {
        self.version == VERSION && self.reserved == [0; 7]
    }

    /// The change is ready one delay after it was recorded, and stays ready for one more delay. The
    /// scope's delay at the time of the run counts, so a raise of the delay also delays the change.
    /// The window scales with the delay, so an owner who chose a long delay also has long to apply.
    pub fn readiness(&self, now: u64, delay_seconds: u64) -> Result<Readiness> {
        let ready_at = self.recorded_at.get().checked_add(delay_seconds).ok_or(ProgramError::ArithmeticOverflow)?;
        let expires_at = ready_at.checked_add(delay_seconds).ok_or(ProgramError::ArithmeticOverflow)?;

        Ok(match now {
            now if now < ready_at => Readiness::Waiting,
            now if now < expires_at => Readiness::Ready,
            _ => Readiness::Expired,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    Waiting,
    Ready,
    /// A run of the change records it again.
    Expired,
}
