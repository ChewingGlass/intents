//! The tick arrays of a swap, as `get_start_tick_indexes` in the Whirlpool program's
//! `util/sparse_swap.rs` finds them. A tick array holds 88 ticks, so it spans 88 tick spacings.
//!
//! The build names a window of five arrays around an anchor array: one behind it, the anchor, and
//! three ahead in the swap's direction. Whirlpool's sparse swap reads the arrays that the live price
//! needs from all the arrays that the swap names. So the swap runs, and builds the same accounts,
//! while the price stays within one array of the anchor.
//!
//! `orca-builder` names these arrays onchain, and the service prices a pool over the same arrays.
//! The two are in different Cargo workspaces, so this crate holds the one copy of the logic.

#![cfg_attr(not(test), no_std)]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

use core::num::NonZeroU16;

const TICK_ARRAY_SIZE: i32 = 88;
const MIN_TICK_INDEX: i32 = -443_636;
const MAX_TICK_INDEX: i32 = 443_636;
const WINDOW_ARRAYS: usize = 5;
/// The arrays of a window, relative to the anchor, in swap order when the price falls.
const WINDOW_DOWN: [i32; WINDOW_ARRAYS] = [1, 0, -1, -2, -3];

/// The side of the pool that a swap pays in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    AToB,
    BToA,
}

/// The valid starts of a window, in swap order. The window holds only the first `len` starts.
#[derive(Clone, Copy)]
pub struct TickArrayWindow {
    starts: [i32; WINDOW_ARRAYS],
    len: usize,
}

impl TickArrayWindow {
    const EMPTY: Self = Self { starts: [0; WINDOW_ARRAYS], len: 0 };

    pub fn starts(&self) -> impl ExactSizeIterator<Item = i32> {
        self.starts.into_iter().take(self.len)
    }

    fn with(self, start: i32) -> Option<Self> {
        let mut starts = self.starts;
        *starts.get_mut(self.len)? = start;

        Some(Self { starts, len: self.len.checked_add(1)? })
    }
}

/// The start of the tick array that holds `tick`.
pub fn array_start(tick: i32, tick_spacing: NonZeroU16) -> Option<i32> {
    let span = array_span(tick_spacing)?;

    tick.checked_div_euclid(span)?.checked_mul(span)
}

/// The valid starts of the window around the array that starts at `anchor`, each once, in swap
/// order. A swap up mirrors a swap down. The offsets differ and the span is not zero, so no start
/// repeats.
pub fn tick_array_window(anchor: i32, tick_spacing: NonZeroU16, direction: Direction) -> Option<TickArrayWindow> {
    let span = array_span(tick_spacing)?;
    let sign = match direction {
        Direction::AToB => 1,
        Direction::BToA => -1,
    };

    WINDOW_DOWN.iter().try_fold(TickArrayWindow::EMPTY, |window, offset| {
        let start = offset.checked_mul(sign)?.checked_mul(span)?.checked_add(anchor)?;

        match is_valid_start(start, span) {
            true => window.with(start),
            false => Some(window),
        }
    })
}

/// Whether `anchor` starts an array, and the live tick is in it or in an array next to it.
pub fn window_holds(anchor: i32, tick_current: i32, tick_spacing: NonZeroU16) -> bool {
    let (Some(span), Some(live)) = (array_span(tick_spacing), array_start(tick_current, tick_spacing)) else {
        return false;
    };

    array_start(anchor, tick_spacing) == Some(anchor)
        && live.checked_sub(anchor).and_then(i32::checked_abs).is_some_and(|distance| distance <= span)
}

fn array_span(tick_spacing: NonZeroU16) -> Option<i32> {
    i32::from(tick_spacing.get()).checked_mul(TICK_ARRAY_SIZE)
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

    fn window(anchor: i32, tick_spacing: u16, direction: Direction) -> Option<Vec<i32>> {
        tick_array_window(anchor, spacing(tick_spacing), direction).map(|window| window.starts().collect())
    }

    #[test]
    fn the_anchor_is_the_array_that_holds_the_tick() {
        assert_eq!(array_start(-1, spacing(1)), Some(-88));
        assert_eq!(array_start(5_632, spacing(64)), Some(5_632));
        assert_eq!(array_start(-115_097, spacing(64)), Some(-118_272));
    }

    #[test]
    fn a_swap_down_names_one_array_above_and_three_below() {
        assert_eq!(window(0, 1, Direction::AToB), Some(vec![88, 0, -88, -176, -264]));
    }

    #[test]
    fn a_swap_up_names_one_array_below_and_three_above() {
        assert_eq!(window(0, 1, Direction::BToA), Some(vec![-88, 0, 88, 176, 264]));
    }

    #[test]
    fn a_window_at_the_edge_names_only_valid_starts() {
        assert_eq!(window(443_608, 1, Direction::BToA), Some(vec![443_520, 443_608]));
        assert_eq!(window(-443_696, 1, Direction::AToB), Some(vec![-443_608, -443_696]));
    }

    #[test]
    fn the_window_holds_while_the_tick_stays_within_one_array() {
        assert!(window_holds(0, 87, spacing(1)));
        assert!(window_holds(0, 175, spacing(1)));
        assert!(window_holds(0, -88, spacing(1)));
        assert!(!window_holds(0, 176, spacing(1)));
        assert!(!window_holds(0, -89, spacing(1)));
        assert!(!window_holds(5, 5, spacing(1)), "an anchor that starts no array");
    }

    #[test]
    fn the_array_below_the_minimum_tick_is_valid() {
        assert!(is_valid_start(-443_696, 88));
        assert!(!is_valid_start(-443_784, 88));
        assert!(!is_valid_start(443_696, 88));
    }
}
