//! The interface document as it is stored, and the decoders of its entries.

use bytemuck::{Pod, Zeroable};

use super::intent_checks::IntentCheckV1;
use super::sources::{InputSourceV1, InterfaceReadV1, ReadInputV1};
use super::witnesses::WitnessSourceV1;
use crate::{
    Address, DocumentHeaderV1, DocumentIdV1, LiteralV1, PoolRefV1, PostConditionV1, SpecError, Table, Text, ValueRef,
    ValueRefV1, ValueType,
};

pub(crate) const INPUT_SIGNER: u8 = 1;
pub(crate) const INPUT_OPTIONAL: u8 = 2;
/// The input changes no value that the transaction moves or sets, such as a lookup table
/// that only shortens it, so an implementation's message need not print it.
pub(crate) const INPUT_NO_EFFECT: u8 = 4;
/// A client ranks routes by the input's quoted value, a higher value first.
pub(crate) const INPUT_RANK_HIGHER: u8 = 8;
/// A client ranks routes by the input's quoted value, a lower value first.
pub(crate) const INPUT_RANK_LOWER: u8 = 16;

/// The order in which a client ranks the routes of an intent by the value that each route's quote
/// gives a ranked input. An inflow minimum ranks higher first, and a cost ranks lower
/// first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rank {
    Higher,
    Lower,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InterfaceDocV1 {
    pub header: DocumentHeaderV1,
    pub id: DocumentIdV1,
    pub name: Text,
    pub display: Text,
    pub inputs: Table<InputV1>,
    pub outputs: Table<OutputV1>,
    pub post_conditions: Table<PostConditionV1>,
    pub addresses: Table<Address>,
    pub literals: Table<LiteralV1>,
    /// One `ValueRefV1` for each output, in order: the mint of its `amount` display, or source
    /// `None`.
    pub output_amount_mints: Table<ValueRefV1>,
    pub landed_outputs: Table<LandedOutputV1>,
    pub suggestions: InterfaceSuggestionsV1,
    pub reads: Table<InterfaceReadV1>,
    pub read_inputs: Table<ReadInputV1>,
    pub input_sources: Table<InputSourceV1>,
    pub keywords: Table<Text>,
    pub witness_sources: Table<WitnessSourceV1>,
    pub intent_checks: Table<IntentCheckV1>,
    pub pool: PoolRefV1,
    /// [`INTERFACE_READ`], or zero.
    pub flags: u8,
}

const _: () = assert!(core::mem::size_of::<InterfaceDocV1>() == 169);
const _: () = assert!(core::mem::align_of::<InterfaceDocV1>() == 1);
const _: () = assert!(core::mem::offset_of!(InterfaceDocV1, output_amount_mints) == 101);
const _: () = assert!(core::mem::offset_of!(InterfaceDocV1, suggestions) == 107);
const _: () = assert!(core::mem::offset_of!(InterfaceDocV1, reads) == 146);
const _: () = assert!(core::mem::offset_of!(InterfaceDocV1, pool) == 164);

/// The interface reads chain state and builds no instructions (`DESIGN.md`, 4.20).
pub const INTERFACE_READ: u8 = 1;

/// A value that the intent reports after its transaction lands, such as the shares that a deposit
/// minted. It is an accounting value: no check bounds it, so no postcondition or plan message names it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct LandedOutputV1 {
    pub name: Text,
    pub value_type: u8,
    /// The mint for an `amount` display, or source `None`.
    pub amount_mint: ValueRefV1,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InputV1 {
    pub name: Text,
    pub value_type: u8,
    pub flags: u8,
    /// The mint for an `amount` display, or source `None`.
    pub amount_mint: ValueRefV1,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct OutputV1 {
    pub name: Text,
    pub value_type: u8,
}

impl InputV1 {
    #[cfg(not(target_os = "solana"))]
    pub fn new(name: Text, value_type: ValueType, signer: bool, optional: bool, amount_mint: ValueRefV1) -> Self {
        let flags = if signer { INPUT_SIGNER } else { 0 } | if optional { INPUT_OPTIONAL } else { 0 };

        Self { name, value_type: value_type.into(), flags, amount_mint }
    }

    /// The input with [`INPUT_NO_EFFECT`] set.
    #[cfg(not(target_os = "solana"))]
    pub fn without_effect(self) -> Self {
        Self { flags: self.flags | INPUT_NO_EFFECT, ..self }
    }

    /// The input with its rank flag set.
    #[cfg(not(target_os = "solana"))]
    pub fn ranked(self, rank: Rank) -> Self {
        let flag = match rank {
            Rank::Higher => INPUT_RANK_HIGHER,
            Rank::Lower => INPUT_RANK_LOWER,
        };

        Self { flags: self.flags | flag, ..self }
    }

    /// The rank that the input states, or `None`. Both flags at once is `BadCode`.
    pub fn rank(&self) -> Result<Option<Rank>, SpecError> {
        match (self.flags & INPUT_RANK_HIGHER != 0, self.flags & INPUT_RANK_LOWER != 0) {
            (false, false) => Ok(None),
            (true, false) => Ok(Some(Rank::Higher)),
            (false, true) => Ok(Some(Rank::Lower)),
            (true, true) => Err(SpecError::BadCode),
        }
    }

    pub fn signer(&self) -> bool {
        self.flags & INPUT_SIGNER != 0
    }

    /// Whether the input can change what the transaction does. Every input can, unless it states
    /// `"affects": false`.
    pub fn affects(&self) -> bool {
        self.flags & INPUT_NO_EFFECT == 0
    }

    pub fn optional(&self) -> bool {
        self.flags & INPUT_OPTIONAL != 0
    }

    /// The borsh value `held` without its option tag, or `None` when an optional input is absent.
    pub fn present<'b>(&self, held: &'b [u8]) -> Option<&'b [u8]> {
        match self.optional() {
            true => held.strip_prefix(&[1]),
            false => Some(held),
        }
    }

    pub fn value_type(&self) -> Result<ValueType, SpecError> {
        ValueType::try_from(self.value_type)
    }

    pub fn amount_mint(&self) -> Result<ValueRef, SpecError> {
        ValueRef::try_from(self.amount_mint)
    }
}

impl OutputV1 {
    #[cfg(not(target_os = "solana"))]
    pub fn new(name: Text, value_type: ValueType, optional: bool) -> Self {
        let flag = if optional { OUTPUT_OPTIONAL } else { 0 };

        Self { name, value_type: u8::from(value_type) | flag }
    }

    pub fn value_type(&self) -> Result<ValueType, SpecError> {
        ValueType::try_from(self.value_type & !OUTPUT_OPTIONAL)
    }

    /// Whether the output can be absent. Its borsh value then starts with an option tag, as an
    /// optional input's does.
    pub fn optional(&self) -> bool {
        self.value_type & OUTPUT_OPTIONAL != 0
    }
}

/// Marks an output's value type as optional.
pub const OUTPUT_OPTIONAL: u8 = 0x40;

/// The labels list that suggests values for the inputs, and the kind of entry that each input takes. A UI lists them. No message prints them, because the
/// list's owner can change them (`DESIGN.md`, 4.5).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InterfaceSuggestionsV1 {
    /// The organization that owns the list, or zero when the interface names none.
    pub owner: crate::Address,
    /// The list's name. Its SHA-256 is a seed of the list's address.
    pub name: Text,
    pub input_kinds: Table<InputKindV1>,
}

/// The kind of the suggestions for one input, such as `kamino.vault`, or the kind of one output.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InputKindV1 {
    /// The input, or the output with [`OUTPUT_KIND`] set.
    pub input: u8,
    pub kind: Text,
}

/// Marks an `InputKindV1` that names an output, such as a multisig that the intent creates.
pub const OUTPUT_KIND: u8 = 0x80;

impl LandedOutputV1 {
    pub fn value_type(&self) -> Result<ValueType, SpecError> {
        ValueType::try_from(self.value_type)
    }

    pub fn amount_mint(&self) -> Result<ValueRef, SpecError> {
        ValueRef::try_from(self.amount_mint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn layouts_are_pinned() {
        assert_eq!(size_of::<InputV1>(), 8);
        assert_eq!(size_of::<OutputV1>(), 5);
        assert_eq!(size_of::<LandedOutputV1>(), 7);
        assert_eq!(size_of::<InterfaceSuggestionsV1>(), 39);
        assert_eq!(size_of::<InputKindV1>(), 5);
    }

    #[test]
    fn the_rank_flags_are_pinned() {
        assert_eq!([INPUT_RANK_HIGHER, INPUT_RANK_LOWER], [8, 16]);
    }

    mod properties {
        use super::super::*;
        use proptest::prelude::*;

        proptest! {
            #[test]
            fn arbitrary_flags_never_panic(flags in any::<u8>()) {
                let input = InputV1 { flags, ..InputV1::default() };

                let _ = input.rank();
            }

            #[test]
            fn a_rank_round_trips(higher in any::<bool>(), flags in 0u8..8) {
                let rank = if higher { Rank::Higher } else { Rank::Lower };
                let input = InputV1 { flags, ..InputV1::default() }.ranked(rank);

                prop_assert_eq!(input.rank(), Ok(Some(rank)));
                prop_assert_eq!(input.flags & 7, flags);
            }
        }
    }
}
