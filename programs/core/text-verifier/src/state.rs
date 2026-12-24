//! The pause of the verifier. While it is set, the verifier refuses every intent and every relayed
//! cancel. An unpaid cancel never reads it. The upgrade authority creates it and names its admin.
//! The admin names the pause authority, which only sets the pause. The admin sets and clears it. `program!` stamps the
//! account, because Anchor ties its owner to `crate::ID`.
//!
//! A pause ends by itself after `MAX_PAUSE_SLOTS`, and the next one starts only `MIN_RUNNING_SLOTS`
//! after it ends. An immutable verifier has no upgrade authority to replace its admin. So a stolen
//! or lost admin key holds the wallets of the verifier for 14 days at most, and their owners then
//! have 3 days to migrate.

use anchor_lang::prelude::*;

use crate::error::VectorTextError;

pub const PAUSE_SEED: &[u8] = b"pause";

/// The longest pause: 14 days of 400 ms slots.
pub const MAX_PAUSE_SLOTS: u64 = 3_024_000;
/// The shortest run between two pauses: 3 days of 400 ms slots.
pub const MIN_RUNNING_SLOTS: u64 = 648_000;

/// A day of 86,400 seconds holds 216,000 slots of 400 ms.
const SLOTS_PER_DAY: u64 = 216_000;
const _: () = assert!(SLOTS_PER_DAY * 400 == 24 * 60 * 60 * 1_000);
const _: () = assert!(MAX_PAUSE_SLOTS == 14 * SLOTS_PER_DAY);
const _: () = assert!(MIN_RUNNING_SLOTS == 3 * SLOTS_PER_DAY);

/// The slot at which the last pause ends, or zero before the first pause. Only [`Self::start`]
/// makes a pause, so no pause outlasts `MAX_PAUSE_SLOTS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PausedUntil(u64);

impl PausedUntil {
    pub const NEVER: Self = Self(0);

    pub fn of(stored: u64) -> Self {
        Self(stored)
    }

    pub fn slot(self) -> u64 {
        self.0
    }

    pub fn running(self, now: u64) -> bool {
        now >= self.0
    }

    /// A pause from `now` to `MAX_PAUSE_SLOTS` later. It fails while a pause holds, and until the
    /// verifier ran for `MIN_RUNNING_SLOTS` after the last pause.
    pub fn start(self, now: u64) -> Result<Self> {
        let next_start = self.0.checked_add(MIN_RUNNING_SLOTS).ok_or(ProgramError::ArithmeticOverflow)?;
        require!(self == Self::NEVER || now >= next_start, VectorTextError::PauseTooSoon);

        Ok(Self(now.checked_add(MAX_PAUSE_SLOTS).ok_or(ProgramError::ArithmeticOverflow)?))
    }

    /// The pause, ended at `now` unless it ended before.
    pub fn end(self, now: u64) -> Self {
        Self(self.0.min(now))
    }
}

/// Refuses the zero address as a pause role, which no one could sign for.
#[inline]
pub fn require_key(key: &Address) -> Result<()> {
    require!(key != &Address::default(), ProgramError::InvalidArgument);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: u64 = 50_000_000;

    #[test]
    fn a_pause_ends_after_its_bound_and_the_next_waits_for_a_run() {
        let paused = PausedUntil::NEVER.start(AT).unwrap();
        assert_eq!(paused.slot(), AT + MAX_PAUSE_SLOTS);
        assert!(!paused.running(AT + MAX_PAUSE_SLOTS - 1));
        assert!(paused.running(AT + MAX_PAUSE_SLOTS));

        assert!(paused.start(AT + 1).is_err());
        assert!(paused.start(paused.slot() + MIN_RUNNING_SLOTS - 1).is_err());
        assert!(paused.start(paused.slot() + MIN_RUNNING_SLOTS).is_ok());
    }

    #[test]
    fn an_unpause_ends_the_pause_and_starts_the_run() {
        let ended = PausedUntil::NEVER.start(AT).unwrap().end(AT + 10);
        assert!(ended.running(AT + 10));
        assert!(ended.start(AT + 10 + MIN_RUNNING_SLOTS - 1).is_err());
        assert!(ended.start(AT + 10 + MIN_RUNNING_SLOTS).is_ok());

        let expired = PausedUntil::NEVER.start(AT).unwrap();
        assert_eq!(expired.end(AT + 2 * MAX_PAUSE_SLOTS), expired);
    }
}
