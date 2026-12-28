//! The argument types that `execute` and the checks share. Anchor reads them with
//! wincode. A slice of a `#[repr(C)]` type of bytes is a cast of the data, so no field here
//! allocates.

use anchor_lang::prelude::*;
use intents_spec::wire::{Index, Inputs, MeasuredOutputs};

/// A number of passed accounts that form one run, such as an implementation's table.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct AccountCount {
    count: u8,
}

impl AccountCount {
    pub const fn new(count: u8) -> Self {
        Self { count }
    }

    pub fn count(self) -> usize {
        usize::from(self.count)
    }

    /// The run at the start of `accounts`, or `None` when `accounts` is shorter.
    pub fn first<T>(self, accounts: &[T]) -> Option<&[T]> {
        accounts.get(..self.count())
    }
}

/// The position of one account in a run of passed accounts.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct AccountSlot {
    position: u8,
}

impl AccountSlot {
    pub const fn new(position: u8) -> Self {
        Self { position }
    }

    /// The account at this position of `accounts`, or `None` when `accounts` is shorter.
    pub fn of<T>(self, accounts: &[T]) -> Option<&T> {
        accounts.get(usize::from(self.position))
    }
}

/// An input that takes the amount that an earlier step adds
/// (`intents_spec::invocation::execute_args::ChainedInputV1`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ChainedInput {
    input: u8,
    /// The position of the earlier step in the bundle.
    step: u8,
    /// The measured output of the earlier step's interface.
    output: u8,
}

impl ChainedInput {
    pub fn input(self) -> Index<Inputs> {
        Index::new(self.input)
    }

    pub fn step(self) -> usize {
        usize::from(self.step)
    }

    pub fn output(self) -> Index<MeasuredOutputs> {
        Index::new(self.output)
    }
}

/// The signer's label book and the entries of it that the text prints.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct LabelHints<'a> {
    pub book: Address,
    pub entries: &'a [LabelEntryIndex],
}

/// The position of an entry in a label book.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct LabelEntryIndex {
    le_bytes: [u8; 2],
}

impl LabelEntryIndex {
    pub fn position(self) -> usize {
        usize::from(u16::from_le_bytes(self.le_bytes))
    }
}

const _: () = {
    assert!(size_of::<LabelEntryIndex>() == 2);
    assert!(size_of::<AccountCount>() == 1);
    assert!(size_of::<AccountSlot>() == 1);
    assert!(size_of::<ChainedInput>() == 3);
};
