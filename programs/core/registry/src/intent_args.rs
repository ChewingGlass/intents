//! The argument types that `begin_intent` and `begin_inner_intent` share. Anchor reads them with
//! wincode. A slice of a `#[repr(C)]` type of bytes is a cast of the data, so no field here
//! allocates except the list of output intents.
//!
//! The intent and the indexed instructions stay bytes. Each is a document with its own decoder
//! (`intents_spec::Intent`, `intents_spec::builder::IndexedInstructions`), which reads it in place.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::{wincode, BORSH_CONFIG};
use intents_spec::{AccountRole, SpecError};

/// The role of one account of the built instructions, as the caller states it.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct BuilderRole {
    code: u8,
}

impl BuilderRole {
    pub const fn new(role: AccountRole) -> Self {
        Self { code: role.code() }
    }

    pub fn role(self) -> core::result::Result<AccountRole, SpecError> {
        AccountRole::try_from(self.code)
    }
}

/// A number of passed accounts that form one run, such as the accounts of an output intent.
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

/// The output intent of one intent output: the intent that builds the instructions that the output
/// binds. Its accounts are the two indexes, the two versions, the implementation's table and a
/// builder's last round, then any other account that its instructions or its message name.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct OutputIntentArgsV1<'a> {
    pub accounts_len: AccountCount,
    /// The implementation's table and a builder's last round, after the versions.
    pub chain_len: AccountCount,
    /// The rent payer's position in the accounts after the versions.
    pub rent_payer: AccountSlot,
    /// The intent in its compact binary form.
    pub intent: &'a [u8],
    /// Each output in borsh, in interface order.
    pub outputs: &'a [u8],
    pub bumps: &'a [u8],
    pub builder_bumps: &'a [u8],
    /// `intents_spec::builder::IndexedInstructions`, which index the accounts after the versions.
    pub instructions: &'a [u8],
}

/// The stated intent of a builder, whose two indexes follow the output intents' accounts.
#[derive(Clone, Copy, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct StatedArgsV1<'a> {
    /// The build that the recipe's builder checks.
    pub build: &'a [u8],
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

/// The output intents and the stated intent, whose accounts follow the begin call's own accounts.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct NestedIntents<'a> {
    /// The output intent of each intent output (`verify::nested`), in output order.
    pub output_intents: Vec<OutputIntentArgsV1<'a>>,
    pub stated: Option<StatedArgsV1<'a>>,
}

/// [`NestedIntents`] in borsh, or empty for none. It is decoded only when it is not empty: as a
/// field of the arguments, the list of output intents costs each begin call about 160 CU.
#[derive(Clone, Copy, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct EncodedNestedIntents<'a> {
    bytes: &'a [u8],
}

impl<'a> EncodedNestedIntents<'a> {
    pub const NONE: Self = Self { bytes: &[] };

    pub fn decode(self) -> core::result::Result<NestedIntents<'a>, wincode::ReadError> {
        if self.bytes.is_empty() {
            return Ok(NestedIntents { output_intents: Vec::new(), stated: None });
        }

        wincode::config::deserialize_exact(self.bytes, BORSH_CONFIG)
    }
}

const _: () = {
    assert!(size_of::<BuilderRole>() == 1);
    assert!(size_of::<LabelEntryIndex>() == 2);
    assert!(size_of::<AccountCount>() == 1);
    assert!(size_of::<AccountSlot>() == 1);
};
