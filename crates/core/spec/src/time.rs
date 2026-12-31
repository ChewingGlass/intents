//! UTC times as ISO 8601 text, from Unix seconds, and the decimal digits that they use.

#[cfg(not(target_os = "solana"))]
use alloc::string::String;

/// The digits of `u64::MAX`, the longest year.
const MAX_DIGITS: usize = 20;

/// A day of the proleptic Gregorian calendar.
struct CivilDate {
    year: u64,
    month: u64,
    day: u64,
}

/// Appends `value` in decimal with at least `width` digits, so `5` with width 2 is `05`. A width
/// above 20, the digits of `u64::MAX`, prints 20.
#[cfg(not(target_os = "solana"))]
pub fn push_integer(text: &mut String, value: u64, width: usize) {
    text.extend(Decimal::of(value, width).as_bytes().iter().map(|digit| char::from(*digit)));
}

/// The digits that [`push_integer`] appends, at the end of the place of the longest number.
pub(crate) struct Decimal {
    digits: [u8; MAX_DIGITS],
    start: usize,
}

impl Decimal {
    pub(crate) fn of(value: u64, width: usize) -> Self {
        let low_first = core::iter::successors(Some(value), |rest| (*rest >= 10).then(|| rest.div_euclid(10)));
        let mut digits = [b'0'; MAX_DIGITS];
        let len = digits.iter_mut().rev().zip(low_first).map(|(digit, rest)| *digit = ascii_digit(rest)).count();

        Self { digits, start: MAX_DIGITS.saturating_sub(len.max(width)) }
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        self.digits.get(self.start..).unwrap_or_default()
    }
}

fn ascii_digit(value: u64) -> u8 {
    u8::try_from(value.rem_euclid(10)).map_or(b'0', |digit| b'0'.saturating_add(digit))
}

fn two_digits(value: u64) -> [u8; 2] {
    [ascii_digit(value.div_euclid(10)), ascii_digit(value)]
}

/// `2026-11-15T11:42:10Z`, held in place: the year at the end of its place, then 16 bytes.
pub struct UtcTime {
    bytes: [u8; MAX_DIGITS + 16],
    start: usize,
}

impl UtcTime {
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.bytes.get(self.start..).unwrap_or_default()).unwrap_or_default()
    }
}

/// `2026-11-15T11:42:10Z`.
pub fn utc_time(unix_seconds: u64) -> UtcTime {
    let CivilDate { year, month, day } = civil_date(unix_seconds.div_euclid(86_400));
    let [[mo1, mo2], [d1, d2]] = [month, day].map(two_digits);
    let [h1, h2, _, mi1, mi2, _, s1, s2] = utc_clock(unix_seconds);
    let Decimal { digits, start } = Decimal::of(year, 4);

    let mut bytes = [0; MAX_DIGITS + 16];
    let (year_place, rest) = bytes.split_at_mut(MAX_DIGITS);
    year_place.copy_from_slice(&digits);
    rest.copy_from_slice(&[b'-', mo1, mo2, b'-', d1, d2, b'T', h1, h2, b':', mi1, mi2, b':', s1, s2, b'Z']);

    UtcTime { bytes, start }
}

/// `11:42:10`, the time of day of [`utc_time`].
#[inline]
pub fn utc_clock(unix_seconds: u64) -> [u8; 8] {
    let rest = unix_seconds % 86_400;
    let [[h1, h2], [m1, m2], [s1, s2]] =
        [rest.div_euclid(3_600), (rest % 3_600).div_euclid(60), rest % 60].map(two_digits);

    [h1, h2, b':', m1, m2, b':', s1, s2]
}

/// A day of the proleptic Gregorian calendar from 1970-01-01, such as `2026-11-30`. The one
/// constructor refuses a day that does not exist, such as `2026-02-30`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDay {
    year: u16,
    month: u8,
    day: u8,
}

impl CalendarDay {
    /// The day, or `None` when the calendar has no such day or it is before 1970.
    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        let days = days_from_civil(CivilDate { year: year.into(), month: month.into(), day: day.into() })?;
        let round_trip = civil_date(days);
        let exists = round_trip.year == u64::from(year)
            && round_trip.month == u64::from(month)
            && round_trip.day == u64::from(day);

        exists.then_some(Self { year, month, day })
    }

    /// `2026-11-30`, with four digits of year and two of month and day.
    pub fn parse(text: &str) -> Option<Self> {
        let [y1, y2, y3, y4, b'-', m1, m2, b'-', d1, d2] = *text.as_bytes() else { return None };
        let number = |digits: &[u8]| -> Option<u16> { core::str::from_utf8(digits).ok()?.parse().ok() };
        let all_digits = [y1, y2, y3, y4, m1, m2, d1, d2].iter().all(u8::is_ascii_digit);

        if !all_digits {
            return None;
        }

        let month = u8::try_from(number(&[m1, m2])?).ok()?;
        let day = u8::try_from(number(&[d1, d2])?).ok()?;

        Self::new(number(&[y1, y2, y3, y4])?, month, day)
    }

    /// The day that holds `unix_seconds`, in UTC. A day after year 65535 is `None`.
    pub fn of_unix_seconds(unix_seconds: u64) -> Option<Self> {
        let CivilDate { year, month, day } = civil_date(unix_seconds.div_euclid(86_400));

        Self::new(year.try_into().ok()?, month.try_into().ok()?, day.try_into().ok()?)
    }

    pub fn year(self) -> u16 {
        self.year
    }

    pub fn month(self) -> u8 {
        self.month
    }

    pub fn day(self) -> u8 {
        self.day
    }

    /// The days from 1970-01-01. The constructor keeps the day on or after it, so this never fails.
    pub fn days_since_epoch(self) -> u64 {
        days_from_civil(CivilDate { year: self.year.into(), month: self.month.into(), day: self.day.into() })
            .unwrap_or_default()
    }

    /// The days from `earlier` to this day, or zero when `earlier` is later.
    pub fn days_after(self, earlier: Self) -> u64 {
        self.days_since_epoch().saturating_sub(earlier.days_since_epoch())
    }
}

impl core::fmt::Display for CalendarDay {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Howard Hinnant's `days_from_civil`, or `None` for a month outside 1 to 12 or a day before 1970.
fn days_from_civil(date: CivilDate) -> Option<u64> {
    let CivilDate { year, month, day } = date;

    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let year = year.checked_sub(u64::from(month <= 2))?;
    let era = year.div_euclid(400);
    let year_of_era = year.checked_sub(era.checked_mul(400)?)?;
    let shifted_month = if month > 2 { month.checked_sub(3)? } else { month.checked_add(9)? };
    let day_of_year = shifted_month.checked_mul(153)?.checked_add(2)?.div_euclid(5).checked_add(day)?.checked_sub(1)?;
    let day_of_era = year_of_era
        .checked_mul(365)?
        .checked_add(year_of_era.div_euclid(4))?
        .checked_sub(year_of_era.div_euclid(100))?
        .checked_add(day_of_year)?;

    era.checked_mul(146_097)?.checked_add(day_of_era)?.checked_sub(719_468)
}

/// Howard Hinnant's `civil_from_days`, for days since 1970-01-01.
fn civil_date(days: u64) -> CivilDate {
    let shifted = days.saturating_add(719_468);
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.saturating_sub(era.saturating_mul(146_097));
    let year_of_era = day_of_era
        .saturating_sub(day_of_era.div_euclid(1_460))
        .saturating_add(day_of_era.div_euclid(36_524))
        .saturating_sub(day_of_era.div_euclid(146_096))
        .div_euclid(365);
    let year_days = year_of_era
        .saturating_mul(365)
        .saturating_add(year_of_era.div_euclid(4))
        .saturating_sub(year_of_era.div_euclid(100));
    let day_of_year = day_of_era.saturating_sub(year_days);
    let month_index = day_of_year.saturating_mul(5).saturating_add(2).div_euclid(153);
    let day =
        day_of_year.saturating_sub(month_index.saturating_mul(153).saturating_add(2).div_euclid(5)).saturating_add(1);
    let month = if month_index < 10 { month_index.saturating_add(3) } else { month_index.saturating_sub(9) };
    let year = year_of_era.saturating_add(era.saturating_mul(400)).saturating_add(u64::from(month <= 2));

    CivilDate { year, month, day }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn an_integer_pads_to_its_width() {
        let pushed = |value, width| {
            let mut text = String::from("x");
            push_integer(&mut text, value, width);
            text
        };

        assert_eq!(pushed(0, 1), "x0");
        assert_eq!(pushed(5, 2), "x05");
        assert_eq!(pushed(1234, 2), "x1234");
        assert_eq!(pushed(u64::MAX, 4), alloc::format!("x{}", u64::MAX));
    }

    proptest! {
        #[test]
        fn an_integer_prints_as_the_formatter(value in any::<u64>(), width in 0..=20usize) {
            let mut text = String::new();
            push_integer(&mut text, value, width);
            prop_assert_eq!(text, alloc::format!("{value:0width$}"));
        }

        #[test]
        fn the_clock_is_the_time_of_day_of_the_utc_time(unix_seconds in any::<u64>()) {
            let clock = utc_clock(unix_seconds);

            let time = utc_time(unix_seconds);
            prop_assert!(time.as_str().as_bytes().ends_with(&[clock.as_slice(), b"Z"].concat()));
        }
    }

    #[test]
    fn a_calendar_day_exists_or_does_not_construct() {
        let day = CalendarDay::parse("2026-11-30").unwrap();

        assert_eq!((day.year(), day.month(), day.day()), (2026, 11, 30));
        assert_eq!(alloc::format!("{day}"), "2026-11-30");
        assert_eq!(CalendarDay::parse("2024-02-29").map(|day| day.days_since_epoch()), Some(19_782));
        assert_eq!(CalendarDay::of_unix_seconds(1_794_686_400), CalendarDay::new(2026, 11, 14));

        for refused in ["2026-02-29", "2026-13-01", "2026-00-10", "2026-04-31", "1969-12-31", "2026-1-30", "x"] {
            assert_eq!(CalendarDay::parse(refused), None, "{refused}");
        }
    }

    #[test]
    fn days_after_counts_the_days_between() {
        let reviewed = CalendarDay::parse("2026-06-30").unwrap();
        let today = CalendarDay::parse("2026-12-28").unwrap();

        assert_eq!(today.days_after(reviewed), 181);
        assert_eq!(reviewed.days_after(today), 0);
    }

    proptest! {
        #[test]
        fn a_day_round_trips_through_its_days(days in 0u64..8_000_000) {
            let CivilDate { year, month, day } = civil_date(days);
            let day = CalendarDay::new(year.try_into().unwrap(), month.try_into().unwrap(), day.try_into().unwrap());

            prop_assert_eq!(day.map(CalendarDay::days_since_epoch), Some(days));
        }
    }

    #[test]
    fn writes_a_utc_time() {
        assert_eq!(utc_time(0).as_str(), "1970-01-01T00:00:00Z");
        assert_eq!(utc_time(1_794_686_400).as_str(), "2026-11-14T20:00:00Z");
        assert_eq!(utc_time(951_782_400).as_str(), "2000-02-29T00:00:00Z");
    }

    fn formatted(unix_seconds: u64) -> String {
        let (days, rest) = (unix_seconds.div_euclid(86_400), unix_seconds % 86_400);
        let CivilDate { year, month, day } = civil_date(days);
        let (hours, minutes, seconds) = (rest.div_euclid(3_600), (rest % 3_600).div_euclid(60), rest % 60);

        alloc::format!("{year:04}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{seconds:02}Z")
    }

    /// The digits match the formatter's, a year past 9999 included.
    #[test]
    fn writes_the_digits_of_the_formatter() {
        for unix_seconds in [59, 3_599, 86_399, 253_402_300_799, 253_402_300_800, u64::MAX] {
            assert_eq!(utc_time(unix_seconds).as_str(), formatted(unix_seconds));
        }
    }

    proptest! {
        #[test]
        fn any_time_has_the_digits_of_the_formatter(unix_seconds in any::<u64>()) {
            let time = utc_time(unix_seconds);

            prop_assert_eq!(time.as_str(), formatted(unix_seconds));
        }
    }
}
