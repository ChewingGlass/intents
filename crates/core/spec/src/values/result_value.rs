//! The measured value of a step's result, in the type that the result's declaration states.

use bytemuck::{CheckedBitPattern, NoUninit};

use crate::wire::{PodI128, PodU64, Zero, Zero10, Zero16, Zero24, Zero4, Zero6};
use crate::Address;

pub const RESULT_VALUE_LEN: usize = 33;

/// A result value as it is stored. A new result type is a new variant.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum ResultValueV1 {
    /// A `tokenBalanceChange`: the balance after the step minus the balance before it.
    TokenBalanceChange {
        change: PodI128,
        zero: Zero16,
    } = 1,
    Amount {
        amount: PodU64,
        zero: Zero24,
    } = 2,
    Address(Address) = 3,
}

const _: () = assert!(core::mem::size_of::<ResultValueV1>() == RESULT_VALUE_LEN);

const Z10: Zero10 = Zero10(
    Zero::Zero,
    Zero::Zero,
    Zero::Zero,
    Zero::Zero,
    Zero::Zero,
    Zero::Zero,
    Zero::Zero,
    Zero::Zero,
    Zero::Zero,
    Zero::Zero,
);

impl ResultValueV1 {
    pub const fn token_balance_change(change: i128) -> Self {
        let z6 = Zero6(Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero);

        Self::TokenBalanceChange { change: PodI128::new(change), zero: Zero16(Z10, z6) }
    }

    pub const fn amount(amount: u64) -> Self {
        let z4 = Zero4(Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero);

        Self::Amount { amount: PodU64::new(amount), zero: Zero24(Z10, Z10, z4) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Checked;

    #[test]
    fn each_variant_keeps_its_stored_bytes() {
        let change = Checked::<_, RESULT_VALUE_LEN>::new(ResultValueV1::token_balance_change(-2)).to_bytes();
        let amount = Checked::<_, RESULT_VALUE_LEN>::new(ResultValueV1::amount(7)).to_bytes();
        let address = Checked::<_, RESULT_VALUE_LEN>::new(ResultValueV1::Address(Address([9; 32]))).to_bytes();

        assert_eq!(change.get(..17), Some([&[1, 0xfe][..], &[0xff; 15]].concat().as_slice()));
        assert_eq!(change.get(17..), Some(&[0; 16][..]));
        assert_eq!(amount.get(..9), Some(&[2, 7, 0, 0, 0, 0, 0, 0, 0][..]));
        assert_eq!(amount.get(9..), Some(&[0; 24][..]));
        assert_eq!(address.get(..2), Some(&[3, 9][..]));
    }

    #[test]
    fn a_padding_byte_or_an_unknown_tag_does_not_decode() {
        let mut padded = Checked::<_, RESULT_VALUE_LEN>::new(ResultValueV1::amount(7)).to_bytes();
        padded[32] = 1;
        let unknown = [4; RESULT_VALUE_LEN];

        assert!(Checked::<ResultValueV1, RESULT_VALUE_LEN>::from_bytes(padded).get().is_err());
        assert!(Checked::<ResultValueV1, RESULT_VALUE_LEN>::from_bytes(unknown).get().is_err());
    }
}
