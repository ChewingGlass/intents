//! Basis points, a share of a whole of 10,000, and the share of a position's liquidity that a
//! withdrawal takes.

use crate::refusal::Refusal;
use crate::u256::{mul_div, Quotient};

/// The whole, in basis points.
pub const WHOLE: u128 = 10_000;

/// A share of a whole, from 0 to 10,000 basis points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bps(u16);

impl Bps {
    /// A slippage, from 0 to the whole.
    pub fn slippage(bps: u16) -> Result<Self, Refusal> {
        match u128::from(bps) <= WHOLE {
            true => Ok(Self(bps)),
            false => Err(Refusal::SlippageOutOfRange),
        }
    }

    /// A share that a withdrawal takes, from 1 to the whole.
    pub fn share(bps: u16) -> Result<Self, Refusal> {
        match bps > 0 && u128::from(bps) <= WHOLE {
            true => Ok(Self(bps)),
            false => Err(Refusal::ShareOutOfRange),
        }
    }

    pub fn get(self) -> u128 {
        u128::from(self.0)
    }
}

/// `share` of `liquidity`, rounded down.
pub fn liquidity_share(liquidity: u128, share: Bps) -> Option<u128> {
    mul_div(liquidity, share.get(), WHOLE).map(Quotient::floor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(bps: u16) -> Bps {
        Bps::share(bps).unwrap()
    }

    #[test]
    fn the_whole_share_takes_all_the_liquidity() {
        assert_eq!(liquidity_share(12_345, share(10_000)), Some(12_345));
        assert_eq!(liquidity_share(12_345, share(5_000)), Some(6_172));
        assert_eq!(liquidity_share(1, share(1)), Some(0));
    }

    #[test]
    fn a_share_outside_one_to_the_whole_is_refused() {
        assert_eq!(Bps::share(0), Err(Refusal::ShareOutOfRange));
        assert_eq!(Bps::share(10_001), Err(Refusal::ShareOutOfRange));
    }

    #[test]
    fn a_slippage_above_the_whole_is_refused() {
        assert_eq!(Bps::slippage(0).map(Bps::get), Ok(0));
        assert_eq!(Bps::slippage(10_000).map(Bps::get), Ok(10_000));
        assert_eq!(Bps::slippage(10_001), Err(Refusal::SlippageOutOfRange));
    }
}
