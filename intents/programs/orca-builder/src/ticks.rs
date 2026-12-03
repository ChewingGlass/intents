//! The tick arrays of a swap, as `get_start_tick_indexes` in the Whirlpool program's
//! `util/sparse_swap.rs` finds them. A tick array holds 88 ticks, so it spans 88 tick spacings.
//!
//! A swap from A to B lowers the price, so it crosses the current array, then the two below it. A
//! swap from B to A crosses the current array, then the two above it. It starts one array higher
//! when the next tick up is in the next array.

use core::num::NonZeroU16;

use crate::whirlpool::Direction;

const TICK_ARRAY_SIZE: i32 = 88;
const MIN_TICK_INDEX: i32 = -443_636;
const MAX_TICK_INDEX: i32 = 443_636;

/// The start ticks of the three tick arrays, in swap order. The program skips a start that is out
/// of range, so the last valid start fills its place, and the program reads each address once.
pub fn tick_array_starts(tick_current: i32, tick_spacing: NonZeroU16, direction: Direction) -> Option<[i32; 3]> {
    let spacing = i32::from(tick_spacing.get());
    let span = spacing.checked_mul(TICK_ARRAY_SIZE)?;
    let base = tick_current.checked_div_euclid(span)?.checked_mul(span)?;
    let next_array = base.checked_add(span)?;

    let offsets: [i32; 3] = match direction {
        Direction::AToB => [0, -1, -2],
        Direction::BToA if tick_current.checked_add(spacing)? >= next_array => [1, 2, 3],
        Direction::BToA => [0, 1, 2],
    };
    let [first, second, third] =
        offsets.map(|offset| offset.checked_mul(span).and_then(|ticks| base.checked_add(ticks)));
    let (first, second, third) = (first?, second?, third?);

    if !is_valid_start(first, span) {
        return None;
    }

    let second = if is_valid_start(second, span) { second } else { first };
    let third = if is_valid_start(third, span) { third } else { second };

    Some([first, second, third])
}

/// `Tick::check_is_valid_start_tick` for a multiple of `span`. The array that holds the minimum
/// tick starts below it.
fn is_valid_start(start: i32, span: i32) -> bool {
    let lowest_start = MIN_TICK_INDEX
        .checked_rem(span)
        .and_then(|rest| rest.checked_add(span))
        .and_then(|shift| MIN_TICK_INDEX.checked_sub(shift));

    match (MIN_TICK_INDEX..=MAX_TICK_INDEX).contains(&start) {
        true => true,
        false => Some(start) == lowest_start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spacing(value: u16) -> NonZeroU16 {
        NonZeroU16::new(value).unwrap()
    }

    #[test]
    fn a_swap_down_takes_the_current_array_and_the_two_below() {
        assert_eq!(tick_array_starts(-1, spacing(1), Direction::AToB), Some([-88, -176, -264]));
        assert_eq!(tick_array_starts(5_632, spacing(64), Direction::AToB), Some([5_632, 0, -5_632]));
    }

    #[test]
    fn a_swap_up_takes_the_current_array_and_the_two_above() {
        assert_eq!(tick_array_starts(-115_097, spacing(64), Direction::BToA), Some([-118_272, -112_640, -107_008]));
    }

    #[test]
    fn a_swap_up_from_the_last_tick_of_an_array_starts_at_the_next_array() {
        assert_eq!(tick_array_starts(-1, spacing(1), Direction::BToA), Some([0, 88, 176]));
        assert_eq!(tick_array_starts(-2, spacing(1), Direction::BToA), Some([-88, 0, 88]));
    }

    #[test]
    fn a_start_out_of_range_repeats_the_last_valid_start() {
        let top = tick_array_starts(MAX_TICK_INDEX, spacing(1), Direction::BToA).unwrap();
        assert_eq!(top, [443_608, 443_608, 443_608]);

        let bottom = tick_array_starts(MIN_TICK_INDEX, spacing(1), Direction::AToB).unwrap();
        assert_eq!(bottom, [-443_696, -443_696, -443_696]);
    }

    #[test]
    fn the_array_below_the_minimum_tick_is_valid() {
        assert!(is_valid_start(-443_696, 88));
        assert!(!is_valid_start(-443_784, 88));
        assert!(!is_valid_start(443_696, 88));
    }
}
