//! The builder results as they are stored. `DESIGN.md`, section 4.2, gives the layout of each.

use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use crate::wire::code::wire_code;
use crate::wire::{Checked, PodU16, PodU32};
use crate::{AccountRole, Address};

/// The rent payer in a built instruction. No instruction names the fee payer, because the runtime
/// charges the fee.
pub const PAYER_RENT_PLACEHOLDER: Address = Address(*b"intents/payer/rent\0\0\0\0\0\0\0\0\0\0\0\0\0\0");

/// Return data holds at most 1,024 bytes. `HashedReadyV1` takes 37 of them.
pub const MAX_HASHED_TAIL: usize = 987;

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum ResultKind {
        Ready = 1,
        MoreAccounts = 2,
        Refused = 3,
        HashedReady = 4,
    }
}

/// The return data of a staged builder. The result is `len` bytes at `offset` in the scratch
/// account, which is account `account_index` of the builder instruction.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ResultPointerV1 {
    pub kind: Checked<ResultKind, 1>,
    pub account_index: u8,
    pub offset: PodU32,
    pub len: PodU32,
}

/// The start of a `Ready` result. The outputs follow, then 32 bytes for each signer, then one byte
/// for each bump, then the instruction section. The bumps are the canonical bump of each program
/// address that the builder derived, in order. `begin_intent` passes them back to the builder.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ReadyHeaderV1 {
    pub num_instructions: u8,
    pub num_signers: u8,
    pub outputs_len: PodU16,
    pub num_bumps: u8,
}

/// The start of one instruction in the instruction section. `num_accounts` entries of
/// `AccountMetaV1` follow, then `data_len` bytes of data.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InstructionHeaderV1 {
    pub program: Address,
    pub num_accounts: u8,
    pub data_len: PodU16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AccountMetaV1 {
    pub address: Address,
    pub role: Checked<AccountRole, 1>,
}

/// The start of a `MoreAccounts` result. The addresses follow.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct MoreAccountsHeaderV1 {
    pub num_addresses: u8,
}

/// The start of a `Refused` result. The code follows, then the message.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct RefusedHeaderV1 {
    pub code_len: u8,
    pub message_len: PodU16,
}

/// The return data of a builder under CPI. 32 bytes for each signer follow, then the outputs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct HashedReadyV1 {
    pub kind: Checked<ResultKind, 1>,
    /// The SHA-256 of the instruction section, with the rent payer that the caller passes in place of
    /// the placeholder.
    pub instructions_hash: [u8; 32],
    /// The number of instructions in the section. `begin_intent` takes the span's length from it.
    pub num_instructions: u8,
    pub num_signers: u8,
    pub outputs_len: PodU16,
}

const _: () = {
    use core::mem::{align_of, offset_of, size_of};

    assert!(size_of::<ResultPointerV1>() == 10 && align_of::<ResultPointerV1>() == 1);
    assert!(offset_of!(ResultPointerV1, account_index) == 1);
    assert!(offset_of!(ResultPointerV1, offset) == 2);
    assert!(offset_of!(ResultPointerV1, len) == 6);

    assert!(size_of::<ReadyHeaderV1>() == 5 && align_of::<ReadyHeaderV1>() == 1);
    assert!(offset_of!(ReadyHeaderV1, num_signers) == 1);
    assert!(offset_of!(ReadyHeaderV1, outputs_len) == 2);
    assert!(offset_of!(ReadyHeaderV1, num_bumps) == 4);

    assert!(size_of::<InstructionHeaderV1>() == 35 && align_of::<InstructionHeaderV1>() == 1);
    assert!(offset_of!(InstructionHeaderV1, num_accounts) == 32);
    assert!(offset_of!(InstructionHeaderV1, data_len) == 33);

    assert!(size_of::<AccountMetaV1>() == 33 && align_of::<AccountMetaV1>() == 1);
    assert!(offset_of!(AccountMetaV1, role) == 32);

    assert!(size_of::<MoreAccountsHeaderV1>() == 1);

    assert!(size_of::<RefusedHeaderV1>() == 3 && align_of::<RefusedHeaderV1>() == 1);
    assert!(offset_of!(RefusedHeaderV1, message_len) == 1);

    assert!(size_of::<HashedReadyV1>() == 37 && align_of::<HashedReadyV1>() == 1);
    assert!(offset_of!(HashedReadyV1, instructions_hash) == 1);
    assert!(offset_of!(HashedReadyV1, num_instructions) == 33);
    assert!(offset_of!(HashedReadyV1, num_signers) == 34);
    assert!(offset_of!(HashedReadyV1, outputs_len) == 35);
};
