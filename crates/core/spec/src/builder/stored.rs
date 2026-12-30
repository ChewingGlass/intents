//! The builder results as they are stored. `DESIGN.md`, section 4.2, gives the layout of each.

use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use crate::wire::code::wire_code;
use crate::wire::{Checked, PodU16, PodU32};
use crate::{AccountRole, Address};

/// The rent payer in a built instruction. No instruction names the fee payer, because the runtime
/// charges the fee.
pub const PAYER_RENT_PLACEHOLDER: Address = Address(*b"intents/payer/rent\0\0\0\0\0\0\0\0\0\0\0\0\0\0");

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum ResultKind {
        Built = 1,
        MoreAccounts = 2,
        Refused = 3,
    }
}

/// The return data of a staged builder. The result is `len` bytes at `offset` in the scratch
/// account, which is account `account_index` of the builder instruction.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct ResultPointerV1 {
    pub kind: Checked<ResultKind, 1>,
    pub account_index: u8,
    pub offset: PodU32,
    pub len: PodU32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct AccountMetaV1 {
    pub address: Address,
    pub role: Checked<AccountRole, 1>,
}

/// The start of a `MoreAccounts` result. The addresses follow.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct MoreAccountsHeaderV1 {
    pub num_addresses: u8,
}

/// The start of a `Refused` result. The code follows, then the message.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct RefusedHeaderV1 {
    pub code_len: u8,
    pub message_len: PodU16,
}

/// The action that a `Refused` result can name after its message, for the person to run first and
/// `times` times, such as a stake pool's epoch update. The interface id follows, such as
/// `solana.org/stake.liquid.update@^1`, then `input_count` inputs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct RunFirstHeaderV1 {
    pub interface_len: u8,
    pub input_count: u8,
    pub times: u8,
}

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum RunFirstValueKind {
        /// 32 bytes.
        Address = 1,
        /// 8 bytes, little-endian.
        U64 = 2,
    }
}

/// One input of a run-first action. The input's name follows, then its value.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct RunFirstInputV1 {
    pub name_len: u8,
    pub kind: Checked<RunFirstValueKind, 1>,
}

/// The start of `BuiltV1`, a builder's instructions: the return data under CPI, and the result in
/// scratch in a simulation. The outputs follow, then the stated bytes, then 32 bytes for each inline
/// address, then the instructions in the layout of `IndexedInstructions`. An index below the count of
/// the builder instruction's accounts is a position in them. A higher index is a position in the
/// inline addresses, after those accounts.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct BuiltHeaderV1 {
    pub kind: Checked<ResultKind, 1>,
    pub outputs_len: PodU16,
    pub stated_len: PodU16,
    pub inline_count: u8,
}

const _: () = {
    use core::mem::size_of;

    assert!(size_of::<ResultPointerV1>() == 10);

    assert!(size_of::<AccountMetaV1>() == 33);

    assert!(size_of::<MoreAccountsHeaderV1>() == 1);

    assert!(size_of::<RefusedHeaderV1>() == 3);

    assert!(size_of::<RunFirstHeaderV1>() == 3);

    assert!(size_of::<RunFirstInputV1>() == 2);

    assert!(size_of::<BuiltHeaderV1>() == 6);
};
