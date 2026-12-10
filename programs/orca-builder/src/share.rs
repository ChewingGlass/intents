//! The share of a position's liquidity that a withdrawal takes, in basis points of it.

use crate::refusal::{Refusal, Stop};
use crate::u256::mul_div;

const ALL_BPS: u16 = 10_000;

/// `share_bps` of `liquidity`, rounded down. A share of zero or above the whole is refused.
pub fn liquidity_share(liquidity: u128, share_bps: u16) -> Result<u128, Stop> {
    if share_bps == 0 || share_bps > ALL_BPS {
        return Err(Refusal::ShareOutOfRange.into());
    }

    let share = mul_div(liquidity, u128::from(share_bps), u128::from(ALL_BPS), false);

    Ok(share.ok_or(pinocchio::error::ProgramError::ArithmeticOverflow)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_share_takes_all_the_liquidity() {
        assert_eq!(liquidity_share(12_345, 10_000), Ok(12_345));
        assert_eq!(liquidity_share(12_345, 5_000), Ok(6_172));
        assert_eq!(liquidity_share(1, 1), Ok(0));
    }

    #[test]
    fn a_share_outside_one_to_the_whole_is_refused() {
        assert_eq!(liquidity_share(1, 0), Err(Refusal::ShareOutOfRange.into()));
        assert_eq!(liquidity_share(1, 10_001), Err(Refusal::ShareOutOfRange.into()));
    }
}
