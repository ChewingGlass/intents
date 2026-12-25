//! The pause of the verifier. While it is set, the verifier refuses every intent and every relayed
//! cancel. An unpaid cancel never reads it. The upgrade authority creates it and names its admin.
//! The admin names the pause authority, which only sets the pause. The admin sets and clears it.
//! `program!` stamps the account, because Anchor ties its owner to `crate::ID`.
//!
//! A pause ends by itself `MAX_PAUSE_SECONDS` after it starts, and the next one starts only
//! `MIN_RUNNING_SECONDS` after it ends. An immutable verifier has no upgrade authority to replace its
//! admin. So a stolen or lost admin key holds the wallets of the verifier for 14 days at most, and
//! their owners then have 3 days to migrate. The bounds are in the Clock's unix seconds, so a change
//! of the slot time does not change them.

use anchor_lang::prelude::*;

use crate::error::VectorTextError;

pub const PAUSE_SEED: &[u8] = b"pause";

pub const MAX_PAUSE_SECONDS: u64 = 14 * SECONDS_PER_DAY;
pub const MIN_RUNNING_SECONDS: u64 = 3 * SECONDS_PER_DAY;

const SECONDS_PER_DAY: u64 = 24 * 60 * 60;
const _: () = assert!(MAX_PAUSE_SECONDS == 1_209_600);
const _: () = assert!(MIN_RUNNING_SECONDS == 259_200);

/// The unix time at which the last pause ends, or zero before the first pause. Only [`Self::start`]
/// makes a pause, so no pause outlasts `MAX_PAUSE_SECONDS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PausedUntil(u64);

impl PausedUntil {
    pub const NEVER: Self = Self(0);

    pub fn of(stored: u64) -> Self {
        Self(stored)
    }

    pub fn unix_time(self) -> u64 {
        self.0
    }

    pub fn running(self, now: u64) -> bool {
        now >= self.0
    }

    /// A pause from `now` to `MAX_PAUSE_SECONDS` later. It fails while a pause holds, and until the
    /// verifier ran for `MIN_RUNNING_SECONDS` after the last pause.
    pub fn start(self, now: u64) -> Result<Self> {
        let next_start = self.0.checked_add(MIN_RUNNING_SECONDS).ok_or(ProgramError::ArithmeticOverflow)?;
        require!(self == Self::NEVER || now >= next_start, VectorTextError::PauseTooSoon);

        Ok(Self(now.checked_add(MAX_PAUSE_SECONDS).ok_or(ProgramError::ArithmeticOverflow)?))
    }

    /// The pause, ended at `now` unless it ended before.
    pub fn end(self, now: u64) -> Self {
        Self(self.0.min(now))
    }
}

/// The Clock's unix time, which is never before 1970.
pub fn unix_now() -> Result<u64> {
    u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| ProgramError::InvalidArgument)
}

/// Whether `key` can hold a pause role. No one can sign for the zero address.
#[inline]
pub fn is_role_key(key: &Address) -> bool {
    key != &Address::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: u64 = 1_800_000_000;

    #[test]
    fn a_pause_ends_after_its_bound_and_the_next_waits_for_a_run() {
        let paused = PausedUntil::NEVER.start(AT).unwrap();
        assert_eq!(paused.unix_time(), AT + MAX_PAUSE_SECONDS);
        assert!(!paused.running(AT + MAX_PAUSE_SECONDS - 1));
        assert!(paused.running(AT + MAX_PAUSE_SECONDS));

        assert!(paused.start(AT + 1).is_err());
        assert!(paused.start(paused.unix_time() + MIN_RUNNING_SECONDS - 1).is_err());
        assert!(paused.start(paused.unix_time() + MIN_RUNNING_SECONDS).is_ok());
    }

    #[test]
    fn an_unpause_ends_the_pause_and_starts_the_run() {
        let ended = PausedUntil::NEVER.start(AT).unwrap().end(AT + 10);
        assert!(ended.running(AT + 10));
        assert!(ended.start(AT + 10 + MIN_RUNNING_SECONDS - 1).is_err());
        assert!(ended.start(AT + 10 + MIN_RUNNING_SECONDS).is_ok());

        let expired = PausedUntil::NEVER.start(AT).unwrap();
        assert_eq!(expired.end(AT + 2 * MAX_PAUSE_SECONDS), expired);
    }
}
