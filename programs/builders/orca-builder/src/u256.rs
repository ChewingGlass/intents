//! An unsigned 256-bit integer for the Whirlpool math, whose products of two `u128` values exceed
//! `u128`. It holds only the operations that the math needs.

/// The low 64 bits of a `u128`.
const LOW_64: u128 = 0xFFFF_FFFF_FFFF_FFFF;

/// `hi * 2^128 + lo`. The derived order compares `hi` first, so it is the numeric order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct U256 {
    hi: u128,
    lo: u128,
}

impl U256 {
    pub const ZERO: Self = Self { hi: 0, lo: 0 };

    pub const fn new(hi: u128, lo: u128) -> Self {
        Self { hi, lo }
    }

    pub const fn from_u128(lo: u128) -> Self {
        Self { hi: 0, lo }
    }

    pub fn hi(self) -> u128 {
        self.hi
    }

    /// The full product of `a` and `b`, which always fits in 256 bits.
    pub fn product(a: u128, b: u128) -> Self {
        let (a_hi, a_lo) = (a.wrapping_shr(64), a & LOW_64);
        let (b_hi, b_lo) = (b.wrapping_shr(64), b & LOW_64);

        // Each partial product of two 64-bit halves fits in a `u128`, and the sum fits in 256 bits,
        // so no wrapping operation below loses a bit.
        let (middle, middle_carry) = a_lo.wrapping_mul(b_hi).overflowing_add(a_hi.wrapping_mul(b_lo));
        let (lo, lo_carry) = a_lo.wrapping_mul(b_lo).overflowing_add(middle.wrapping_shl(64));
        let hi = a_hi
            .wrapping_mul(b_hi)
            .wrapping_add(middle.wrapping_shr(64))
            .wrapping_add(u128::from(middle_carry).wrapping_shl(64))
            .wrapping_add(u128::from(lo_carry));

        Self { hi, lo }
    }

    pub fn checked_mul(self, factor: u128) -> Option<Self> {
        let low = Self::product(self.lo, factor);
        let high = Self::product(self.hi, factor);

        if high.hi != 0 {
            return None;
        }

        Some(Self { hi: low.hi.checked_add(high.lo)?, lo: low.lo })
    }

    #[cfg(test)]
    pub fn checked_add(self, other: Self) -> Option<Self> {
        let (lo, carry) = self.lo.overflowing_add(other.lo);
        let hi = self.hi.checked_add(other.hi)?.checked_add(u128::from(carry))?;

        Some(Self { hi, lo })
    }

    /// `self * 2^shift`, or `None` when a set bit leaves the 256 bits.
    pub fn checked_shl(self, shift: u32) -> Option<Self> {
        let shifted = self.wrapping_shl(shift)?;

        (shifted.wrapping_shr(shift)? == self).then_some(shifted)
    }

    /// `self / 2^shift`, rounded down.
    pub fn shr(self, shift: u32) -> Self {
        self.wrapping_shr(shift).unwrap_or(Self::ZERO)
    }

    fn wrapping_shl(self, shift: u32) -> Option<Self> {
        match shift {
            0 => Some(self),
            1..=127 => Some(Self {
                hi: self.hi.wrapping_shl(shift) | self.lo.wrapping_shr(128_u32.checked_sub(shift)?),
                lo: self.lo.wrapping_shl(shift),
            }),
            128..=255 => Some(Self { hi: self.lo.wrapping_shl(shift.checked_sub(128)?), lo: 0 }),
            _ => Some(Self::ZERO),
        }
    }

    fn wrapping_shr(self, shift: u32) -> Option<Self> {
        match shift {
            0 => Some(self),
            1..=127 => Some(Self {
                hi: self.hi.wrapping_shr(shift),
                lo: self.lo.wrapping_shr(shift) | self.hi.wrapping_shl(128_u32.checked_sub(shift)?),
            }),
            128..=255 => Some(Self { hi: 0, lo: self.hi.wrapping_shr(shift.checked_sub(128)?) }),
            _ => Some(Self::ZERO),
        }
    }

    pub fn is_zero(self) -> bool {
        self == Self::ZERO
    }

    pub fn bits(self) -> u32 {
        match self.hi {
            0 => 128_u32.saturating_sub(self.lo.leading_zeros()),
            hi => 256_u32.saturating_sub(hi.leading_zeros()),
        }
    }

    fn bit(self, index: u32) -> bool {
        self.shr(index).lo & 1 == 1
    }

    /// The quotient and the remainder of `self / divisor`, by long division one bit at a time.
    pub fn div_rem(self, divisor: Self) -> Option<DivRem> {
        if divisor.is_zero() {
            return None;
        }

        if self.hi == 0 && divisor.hi == 0 {
            return Some(DivRem {
                quotient: Self::from_u128(self.lo.checked_div(divisor.lo)?),
                remainder: Self::from_u128(self.lo.checked_rem(divisor.lo)?),
            });
        }

        (0..self.bits()).rev().try_fold(DivRem { quotient: Self::ZERO, remainder: Self::ZERO }, |step, index| {
            let carried = step.remainder.hi.leading_zeros() == 0;
            let remainder = step.remainder.wrapping_shl(1)?;
            let remainder = Self { lo: remainder.lo | u128::from(self.bit(index)), ..remainder };
            let quotient = step.quotient.wrapping_shl(1)?;

            // The remainder before the shift is below the divisor, so after it the remainder is below
            // twice the divisor, and one subtraction brings it below the divisor again. A carried bit
            // means the true remainder passed 2^256, which is above any divisor.
            match carried || remainder >= divisor {
                true => Some(DivRem {
                    quotient: Self { lo: quotient.lo | 1, ..quotient },
                    remainder: remainder.wrapping_sub(divisor),
                }),
                false => Some(DivRem { quotient, remainder }),
            }
        })
    }

    fn wrapping_sub(self, other: Self) -> Self {
        let (lo, borrow) = self.lo.overflowing_sub(other.lo);
        let hi = self.hi.wrapping_sub(other.hi).wrapping_sub(u128::from(borrow));

        Self { hi, lo }
    }

    pub fn to_u128(self) -> Option<u128> {
        (self.hi == 0).then_some(self.lo)
    }

    pub fn to_u64(self) -> Option<u64> {
        u64::try_from(self.to_u128()?).ok()
    }
}

pub struct DivRem {
    pub quotient: U256,
    pub remainder: U256,
}

impl U256 {
    /// `self / 2^bits`, when the quotient fits a `u128`.
    pub fn shr_quotient(self, bits: u32) -> Option<Quotient> {
        let floor = self.shr(bits);

        Some(Quotient { floor: floor.to_u128()?, exact: floor.checked_shl(bits) == Some(self) })
    }
}

impl DivRem {
    /// The quotient, when it fits a `u128`. The caller names the direction to round it.
    pub fn to_quotient(&self) -> Option<Quotient> {
        Some(Quotient { floor: self.quotient.to_u128()?, exact: self.remainder.is_zero() })
    }
}

/// A quotient that is not always an integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quotient {
    floor: u128,
    exact: bool,
}

impl Quotient {
    pub fn floor(self) -> u128 {
        self.floor
    }

    #[cfg_attr(not(test), allow(dead_code, reason = "every amount that a builder reads now rounds down"))]
    pub fn ceil(self) -> Option<u128> {
        match self.exact {
            true => Some(self.floor),
            false => self.floor.checked_add(1),
        }
    }
}

/// `a * b / divisor`, or `None` for a zero divisor or a quotient past `u128`.
pub fn mul_div(a: u128, b: u128, divisor: u128) -> Option<Quotient> {
    U256::product(a, b).div_rem(U256::from_u128(divisor))?.to_quotient()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_product_of_two_maximums_fills_256_bits() {
        let product = U256::product(u128::MAX, u128::MAX);

        assert_eq!(product, U256::new(u128::MAX - 1, 1));
    }

    #[test]
    fn long_division_matches_the_product() {
        let a = 0x1234_5678_9abc_def0_1122_3344_5566_7788_u128;
        let b = 0xfedc_ba98_7654_3210_u128 << 40;
        let divisor = U256::from_u128(0x0f0f_0f0f_0f0f_0f0f_0f0f);
        let product = U256::product(a, b);

        let divided = product.div_rem(divisor).unwrap();
        let back = divided.quotient.checked_mul(divisor.lo).unwrap().checked_add(divided.remainder).unwrap();

        assert_eq!(back, product);
        assert!(divided.remainder < divisor);
    }

    #[test]
    fn a_divisor_above_2_255_divides() {
        let divisor = U256::new(u128::MAX, 7);
        let dividend = U256::new(u128::MAX, u128::MAX);

        let divided = dividend.div_rem(divisor).unwrap();

        assert_eq!(divided.quotient, U256::from_u128(1));
        assert_eq!(divided.remainder, U256::from_u128(u128::MAX - 7));
    }

    #[test]
    fn shifts_move_bits_across_the_halves() {
        let one = U256::from_u128(1);

        assert_eq!(one.checked_shl(200).unwrap().shr(200), one);
        assert_eq!(one.checked_shl(128).unwrap(), U256::new(1, 0));
        assert_eq!(U256::new(1, 0).checked_shl(128), None);
        assert_eq!(U256::new(3, 0).shr(1), U256::new(1, 1 << 127));
    }

    #[test]
    fn mul_div_rounds_in_the_named_direction() {
        assert_eq!(mul_div(10, 10, 3).map(Quotient::floor), Some(33));
        assert_eq!(mul_div(10, 10, 3).and_then(Quotient::ceil), Some(34));
        assert_eq!(mul_div(10, 10, 5).and_then(Quotient::ceil), Some(20));
        assert_eq!(mul_div(u128::MAX, 2, 4).map(Quotient::floor), Some(u128::MAX >> 1));
        assert_eq!(mul_div(u128::MAX, 3, 2).and_then(Quotient::ceil), None);
        assert_eq!(mul_div(1, 1, 0), None);
    }
}
