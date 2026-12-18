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

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero1(pub Zero);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero2(pub Zero, pub Zero);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero3(pub Zero, pub Zero, pub Zero);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero4(pub Zero, pub Zero, pub Zero, pub Zero);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero5(pub Zero, pub Zero, pub Zero, pub Zero, pub Zero);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero6(pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero7(pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero9(pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero10(pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero, pub Zero);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero16(pub Zero10, pub Zero6);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub struct Zero24(pub Zero10, pub Zero10, pub Zero4);
