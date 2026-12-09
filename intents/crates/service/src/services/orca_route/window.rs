//! The tick arrays that `build_swap_v1` names, as `programs/orca-builder/src/ticks.rs` finds them:
//! one array behind the array that holds the price, that array, and three ahead in the swap's
//! direction. The route prices a pool over the same arrays, so a swap that the window cannot hold
//! gets no price. The tests here pin the windows that the tests of `ticks.rs` pin.

use core::num::NonZeroU16;

use super::pool::Direction;

const TICK_ARRAY_SIZE: i32 = 88;
const MIN_TICK_INDEX: i32 = -443_636;
const MAX_TICK_INDEX: i32 = 443_636;
/// The arrays of a window, relative to the anchor, in swap order when the price falls.
const WINDOW_DOWN: [i32; 5] = [1, 0, -1, -2, -3];

/// The start of each array of the window around the array that holds `tick`, each once, in swap
/// order.
pub(super) fn tick_array_starts(tick: i32, tick_spacing: NonZeroU16, direction: Direction) -> Option<Vec<i32>> {
    let span = i32::from(tick_spacing.get()).checked_mul(TICK_ARRAY_SIZE)?;
    let anchor = tick.checked_div_euclid(span)?.checked_mul(span)?;
    let sign = match direction {
        Direction::AToB => 1,
        Direction::BToA => -1,
    };
    let starts = WINDOW_DOWN
        .iter()
        .map(|offset| offset.checked_mul(sign)?.checked_mul(span)?.checked_add(anchor))
        .collect::<Option<Vec<i32>>>()?;

    Some(starts.into_iter().filter(|start| is_valid_start(*start, span)).fold(Vec::new(), |mut window, start| {
        if !window.contains(&start) {
            window.push(start);
        }

        window
    }))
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
    fn a_swap_down_names_one_array_above_and_three_below() {
        assert_eq!(tick_array_starts(0, spacing(1), Direction::AToB), Some(vec![88, 0, -88, -176, -264]));
    }

    #[test]
    fn a_swap_up_names_one_array_below_and_three_above() {
        assert_eq!(tick_array_starts(0, spacing(1), Direction::BToA), Some(vec![-88, 0, 88, 176, 264]));
    }

    #[test]
    fn the_anchor_is_the_array_that_holds_the_tick() {
        assert_eq!(tick_array_starts(-115_097, spacing(64), Direction::AToB).unwrap()[1], -118_272);
        assert_eq!(tick_array_starts(-1, spacing(1), Direction::BToA).unwrap()[1], -88);
    }

    #[test]
    fn a_window_at_the_edge_names_only_valid_starts() {
        assert_eq!(tick_array_starts(443_608, spacing(1), Direction::BToA), Some(vec![443_520, 443_608]));
        assert_eq!(tick_array_starts(-443_696, spacing(1), Direction::AToB), Some(vec![-443_608, -443_696]));
    }
}
