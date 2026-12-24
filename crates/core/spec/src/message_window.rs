use alloc::borrow::ToOwned;
use alloc::string::String;
use core::num::NonZeroU32;

use crate::time::utc_time;
use crate::SpecError;

/// How far before the Clock that it reads a text's `Valid from` starts. A load-balanced RPC's nodes
/// can lag one another, and a node behind the one that the planner read still accepts the text.
#[cfg(not(target_os = "solana"))]
pub const CLOCK_SKEW_SECONDS: u64 = 30;

/// The longest time from a text's start to its end, from [`SHORTEST_MAXIMUM_SECONDS`] to
/// [`LONGEST_MAXIMUM_SECONDS`]. A scope holds the choice of its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageAge(NonZeroU32);

impl MessageAge {
    pub const DEFAULT: Self = Self(NonZeroU32::MIN.saturating_add(299));
    pub const LONGEST: Self = Self(NonZeroU32::MIN.saturating_add(LONGEST_MAXIMUM_SECONDS - 1));

    pub const fn seconds(self) -> u32 {
        self.0.get()
    }
}

/// A maximum shorter than this leaves no time for a text that starts `CLOCK_SKEW_SECONDS` early
/// to land.
pub const SHORTEST_MAXIMUM_SECONDS: u32 = 120;
pub const LONGEST_MAXIMUM_SECONDS: u32 = 30 * 24 * 60 * 60;

impl TryFrom<u32> for MessageAge {
    type Error = SpecError;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        let bounded = (SHORTEST_MAXIMUM_SECONDS..=LONGEST_MAXIMUM_SECONDS).contains(&value);

        NonZeroU32::new(value).filter(|_| bounded).map(Self).ok_or(SpecError::OutOfBounds)
    }
}

/// Seconds since the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnixSeconds(pub u64);

/// The time that a reader of the Clock found, such as the registry at `Clock::get`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now(pub UnixSeconds);

/// The times that a signed text states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatedTimes {
    pub issued_at: UnixSeconds,
    pub expires_at: UnixSeconds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MessageWindow {
    issued_at: UnixSeconds,
    expires_at: UnixSeconds,
}

impl MessageWindow {
    pub fn new(stated: StatedTimes, now: Now, maximum: MessageAge) -> Result<Self, SpecError> {
        let StatedTimes { issued_at, expires_at } = stated;
        let Now(now) = now;
        let age = expires_at.0.checked_sub(issued_at.0).ok_or(SpecError::OutOfBounds)?;

        if issued_at > now || now >= expires_at || age == 0 || age > u64::from(maximum.seconds()) {
            return Err(SpecError::OutOfBounds);
        }

        Ok(Self { issued_at, expires_at })
    }

    pub fn issued_at(self) -> UnixSeconds {
        self.issued_at
    }

    pub fn expires_at(self) -> UnixSeconds {
        self.expires_at
    }

    /// `Valid: until <time> UTC`, with the date of the end only when the window crosses a day. The
    /// text omits the start, because the start is `CLOCK_SKEW_SECONDS` before the Clock. The
    /// verifier still refuses a text before its start.
    pub fn text(self) -> String {
        let (from, to) = (DateTime::of(self.issued_at.0), DateTime::of(self.expires_at.0));

        match from.date == to.date {
            true => ["Valid: until ", &to.time, " UTC"].concat(),
            false => ["Valid: until ", &to.date, " ", &to.time, " UTC"].concat(),
        }
    }
}

/// A UTC time as its date and its time of day, such as `2026-12-04` and `05:26:33`.
struct DateTime {
    date: String,
    time: String,
}

impl DateTime {
    fn of(unix_seconds: u64) -> Self {
        let text = utc_time(unix_seconds);
        let part = |range: core::ops::Range<usize>| text.get(range).unwrap_or_default().to_owned();

        Self { date: part(0..10), time: part(11..19) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(issued_at: u64, expires_at: u64, now: u64, maximum: MessageAge) -> Result<MessageWindow, SpecError> {
        let stated = StatedTimes { issued_at: UnixSeconds(issued_at), expires_at: UnixSeconds(expires_at) };

        MessageWindow::new(stated, Now(UnixSeconds(now)), maximum)
    }

    #[test]
    fn default_and_configured_windows_have_exact_bounds() {
        assert_eq!(MessageAge::DEFAULT.seconds(), 300);
        assert!(MessageAge::try_from(0).is_err());
        assert!(MessageAge::try_from(SHORTEST_MAXIMUM_SECONDS - 1).is_err());
        assert!(MessageAge::try_from(LONGEST_MAXIMUM_SECONDS + 1).is_err());
        assert!(window(100, 400, 100, MessageAge::DEFAULT).is_ok());
        assert!(window(100, 401, 100, MessageAge::DEFAULT).is_err());
        assert!(window(100, 400, 99, MessageAge::DEFAULT).is_err());
        assert!(window(100, 400, 400, MessageAge::DEFAULT).is_err());
        assert!(window(100, 100, 100, MessageAge::DEFAULT).is_err());
        assert!(window(101, 100, 100, MessageAge::DEFAULT).is_err());
        let day = MessageAge::try_from(86_400).unwrap();
        assert!(window(100, 86_500, 1000, day).is_ok());
    }

    #[test]
    fn a_window_across_midnight_names_both_dates() {
        let window = window(1_796_428_700, 1_796_428_900, 1_796_428_700, MessageAge::DEFAULT).unwrap();

        assert_eq!(window.text(), "Valid: until 2026-12-05 00:01:40 UTC");
    }

    #[test]
    fn a_window_within_one_day_names_only_the_end_time() {
        let window = window(1_796_428_000, 1_796_428_120, 1_796_428_030, MessageAge::DEFAULT).unwrap();

        assert_eq!(window.text(), "Valid: until 23:48:40 UTC");
    }

    #[test]
    fn the_longest_age_is_the_bound() {
        assert_eq!(MessageAge::LONGEST, MessageAge::try_from(LONGEST_MAXIMUM_SECONDS).unwrap());
        assert_eq!(MessageAge::LONGEST.seconds(), LONGEST_MAXIMUM_SECONDS);
    }
}
