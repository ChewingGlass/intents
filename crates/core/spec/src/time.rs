//! UTC times as ISO 8601 text, from Unix seconds, and the decimal digits that they use.

use alloc::string::String;
use alloc::vec::Vec;

/// The length of a time whose year has four digits.
const UTC_TIME_LEN: usize = 20;

/// A day of the proleptic Gregorian calendar.
struct CivilDate {
    year: u64,
    month: u64,
    day: u64,
}

/// Appends `value` in decimal with at least `width` digits, so `5` with width 2 is `05`. A width
/// above 20, the digits of `u64::MAX`, prints 20.
pub fn push_integer(text: &mut String, value: u64, width: usize) {
    let low_first = core::iter::successors(Some(value), |rest| (*rest >= 10).then(|| rest.div_euclid(10)));
    let mut digits = [b'0'; 20];
    let len = digits.iter_mut().zip(low_first).map(|(digit, rest)| *digit = ascii_digit(rest)).count();

    text.extend(digits.iter().take(len.max(width)).rev().map(|digit| char::from(*digit)));
}

fn ascii_digit(value: u64) -> u8 {
    u8::try_from(value.rem_euclid(10)).map_or(b'0', |digit| b'0'.saturating_add(digit))
}

/// `2026-11-15T11:42:10Z`.
pub fn utc_time(unix_seconds: u64) -> String {
    let (days, rest) = (unix_seconds.div_euclid(86_400), unix_seconds % 86_400);
    let CivilDate { year, month, day } = civil_date(days);
    let fields = [
        (year, 4, '-'),
        (month, 2, '-'),
        (day, 2, 'T'),
        (rest.div_euclid(3_600), 2, ':'),
        ((rest % 3_600).div_euclid(60), 2, ':'),
        (rest % 60, 2, 'Z'),
    ];

    fields.into_iter().fold(String::with_capacity(UTC_TIME_LEN), |mut text, (value, width, end)| {
        push_integer(&mut text, value, width);
        text.push(end);
        text
    })
}

/// Writes `11:42:10`, the time of day of [`utc_time`].
pub fn write_utc_clock(unix_seconds: u64, out: &mut Vec<u8>) {
    let rest = unix_seconds % 86_400;
    let two_digits = |value: u64| [ascii_digit(value.div_euclid(10)), ascii_digit(value)];
    let [[h1, h2], [m1, m2], [s1, s2]] =
        [rest.div_euclid(3_600), (rest % 3_600).div_euclid(60), rest % 60].map(two_digits);

    out.extend_from_slice(&[h1, h2, b':', m1, m2, b':', s1, s2]);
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
            let mut clock = Vec::new();
            write_utc_clock(unix_seconds, &mut clock);

            let time = utc_time(unix_seconds);
            prop_assert!(time.as_bytes().ends_with(&[clock.as_slice(), b"Z"].concat()));
        }
    }

    #[test]
    fn writes_a_utc_time() {
        assert_eq!(utc_time(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_time(1_794_686_400), "2026-11-14T20:00:00Z");
        assert_eq!(utc_time(951_782_400), "2000-02-29T00:00:00Z");
    }

    /// The digits match the formatter's, a year past 9999 included.
    #[test]
    fn writes_the_digits_of_the_formatter() {
        for unix_seconds in [59, 3_599, 86_399, 253_402_300_799, 253_402_300_800, u64::MAX] {
            let (days, rest) = (unix_seconds.div_euclid(86_400), unix_seconds % 86_400);
            let CivilDate { year, month, day } = civil_date(days);
            let (hours, minutes, seconds) = (rest.div_euclid(3_600), (rest % 3_600).div_euclid(60), rest % 60);
            let expected = alloc::format!("{year:04}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{seconds:02}Z");

            assert_eq!(utc_time(unix_seconds), expected);
        }
    }
}
