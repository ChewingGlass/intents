//! A loosening of a scope that waits for the scope's delay.

use anchor_lang::prelude::*;
use intents_spec::limits::GUARD_TIMING_LIMIT_SECONDS;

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

    /// The change is ready one delay after it was recorded. It stays ready for one more delay, and
    /// at least for `GUARD_TIMING_LIMIT_SECONDS`, so that its second run can meet any guard timing.
    pub fn readiness(&self, now: u64, delay_seconds: u64) -> Result<Readiness> {
        let ready_at = self.recorded_at.get().checked_add(delay_seconds).ok_or(ProgramError::ArithmeticOverflow)?;
        let window = delay_seconds.max(u64::from(GUARD_TIMING_LIMIT_SECONDS));
        let expires_at = ready_at.checked_add(window).ok_or(ProgramError::ArithmeticOverflow)?;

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

#[cfg(test)]
mod tests {
    use super::*;

    /// A guard delay or cooldown is shorter than `GUARD_TIMING_LIMIT_SECONDS`, so a second run that
    /// waits for one still lands while the change is ready, however short the scope's delay is.
    #[test]
    fn a_change_stays_ready_for_the_longest_guard_timing() {
        let limit = u64::from(GUARD_TIMING_LIMIT_SECONDS);
        let change = ScopeChangeV1::new([1; 32], 1_000);
        let at = |now: u64, delay: u64| change.readiness(now, delay).unwrap();

        assert_eq!(at(1_000 + 3_599, 3_600), Readiness::Waiting);
        assert_eq!(at(1_000 + 3_600, 3_600), Readiness::Ready);
        assert_eq!(at(1_000 + 3_600 + limit - 1, 3_600), Readiness::Ready);
        assert_eq!(at(1_000 + 3_600 + limit, 3_600), Readiness::Expired);

        let long = 2 * limit;
        assert_eq!(at(1_000 + long + long - 1, long), Readiness::Ready);
        assert_eq!(at(1_000 + long + long, long), Readiness::Expired);
    }
}
