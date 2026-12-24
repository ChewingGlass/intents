//! Padding that only zero bytes are, which makes the smaller variants of a stored enum as long as
//! the largest. A checked read refuses any other byte, so one value has one encoding.

use bytemuck::{CheckedBitPattern, NoUninit};

/// One byte that is zero.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum Zero {
    #[default]
    Zero = 0,
}

/// Defines each `ZeroK` as `K` zero bytes, with `ZERO` as its one value.
macro_rules! zero_padding {
    ($($name:ident($($zero:ident),+);)+) => {
        $(
            #[repr(C)]
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
            pub struct $name($(pub $zero),+);

            impl $name {
                pub const ZERO: Self = Self($($zero::Zero),+);
            }
        )+
    };
}

zero_padding! {
    Zero1(Zero);
    Zero2(Zero, Zero);
    Zero3(Zero, Zero, Zero);
    Zero4(Zero, Zero, Zero, Zero);
    Zero5(Zero, Zero, Zero, Zero, Zero);
    Zero6(Zero, Zero, Zero, Zero, Zero, Zero);
    Zero7(Zero, Zero, Zero, Zero, Zero, Zero, Zero);
    Zero9(Zero, Zero, Zero, Zero, Zero, Zero, Zero, Zero, Zero);
    Zero10(Zero, Zero, Zero, Zero, Zero, Zero, Zero, Zero, Zero, Zero);
}
