//! The entries of an interface's tables, and their decoders.

use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use crate::wire::{wire_flags, Checked, Index, Inputs, Outputs, Zero2};
use crate::{SpecError, Text, ValueRef, ValueType};

wire_flags! {
    pub struct InputFlags {
        SIGNER = 1,
        OPTIONAL = 2,
        /// The input changes no value that the transaction moves or sets, such as a lookup table
        /// that only shortens it, so an implementation's message need not print it.
        NO_EFFECT = 4,
        /// A client ranks routes by the input's quoted value, a higher value first.
        RANK_HIGHER = 8,
        /// A client ranks routes by the input's quoted value, a lower value first.
        RANK_LOWER = 16,
    }
}

wire_flags! {
    pub struct OutputFlags {
        /// The output can be absent. Its borsh value then starts with an option tag, as an optional
        /// input's does.
        OPTIONAL = 1,
    }
}

wire_flags! {
    pub struct InterfaceFlags {
        /// The interface reads chain state and builds no instructions (`DESIGN.md`, 4.20).
        READ = 1,
    }
}

/// How a client shows a value. A new kind of display is a new variant.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum Display {
    Plain(Zero2) = 0,
    /// An amount whose decimal point the decimals of mint `mint` place.
    Amount {
        mint: ValueRef,
    } = 1,
    /// An amount whose decimal point the `u8` value `decimals` places.
    AmountDecimals {
        decimals: ValueRef,
    } = 2,
}

const _: () = assert!(core::mem::size_of::<Display>() == 3);

impl Default for Display {
    fn default() -> Self {
        Self::PLAIN
    }
}

impl Display {
    pub const PLAIN: Self = Self::Plain(Zero2::ZERO);

    /// The value that places the decimal point, or `ValueRef::None` for a plain display.
    pub fn amount_mint(&self) -> Result<ValueRef, SpecError> {
        match *self {
            Self::Plain(_) => Ok(ValueRef::NONE),
            Self::Amount { mint: unit } | Self::AmountDecimals { decimals: unit } => match unit.is_none() {
                true => Err(SpecError::BadCode),
                false => Ok(unit),
            },
        }
    }
}

/// The order in which a client ranks the routes of an intent by the value that each route's quote
/// gives a ranked input. An inflow minimum ranks higher first, and a cost ranks lower
/// first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rank {
    Higher,
    Lower,
}

/// A value that the registry or a client measures after the transaction of an intent lands, such as
/// the shares that a deposit minted. No signer sees it, so no postcondition or plan message names
/// it. A later step of `execute` can read it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct MeasuredOutputV1 {
    pub name: Text,
    pub value_type: Checked<ValueType, 2>,
    pub display: Checked<Display, 3>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct InputV1 {
    pub name: Text,
    pub value_type: Checked<ValueType, 2>,
    pub flags: InputFlags,
    pub display: Checked<Display, 3>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct OutputV1 {
    pub name: Text,
    pub value_type: Checked<ValueType, 2>,
    pub flags: OutputFlags,
    pub display: Checked<Display, 3>,
}

/// Whether an input is a signer, and whether it can be absent.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputMode {
    pub signer: bool,
    pub optional: bool,
}

impl InputV1 {
    #[cfg(not(target_os = "solana"))]
    pub fn new(name: Text, value_type: ValueType, mode: InputMode, display: Display) -> Self {
        let flags = InputFlags::empty().with(InputFlags::SIGNER, mode.signer).with(InputFlags::OPTIONAL, mode.optional);

        Self { name, value_type: Checked::new(value_type), flags, display: Checked::new(display) }
    }

    /// The input with [`InputFlags::NO_EFFECT`] set.
    #[cfg(not(target_os = "solana"))]
    pub fn without_effect(self) -> Self {
        Self { flags: self.flags | InputFlags::NO_EFFECT, ..self }
    }

    /// The input with its rank flag set.
    #[cfg(not(target_os = "solana"))]
    pub fn ranked(self, rank: Rank) -> Self {
        let flag = match rank {
            Rank::Higher => InputFlags::RANK_HIGHER,
            Rank::Lower => InputFlags::RANK_LOWER,
        };

        Self { flags: self.flags | flag, ..self }
    }

    /// The rank that the input states, or `None`. Both flags at once is `BadCode`.
    pub fn rank(&self) -> Result<Option<Rank>, SpecError> {
        match (self.flags.contains(InputFlags::RANK_HIGHER), self.flags.contains(InputFlags::RANK_LOWER)) {
            (false, false) => Ok(None),
            (true, false) => Ok(Some(Rank::Higher)),
            (false, true) => Ok(Some(Rank::Lower)),
            (true, true) => Err(SpecError::BadCode),
        }
    }

    pub fn signer(&self) -> bool {
        self.flags.contains(InputFlags::SIGNER)
    }

    /// Whether the input can change what the transaction does. Every input can, unless it states
    /// `"affects": false`.
    pub fn affects(&self) -> bool {
        !self.flags.contains(InputFlags::NO_EFFECT)
    }

    pub fn optional(&self) -> bool {
        self.flags.contains(InputFlags::OPTIONAL)
    }

    /// The borsh value `held` without its option tag, or `None` when an optional input is absent.
    #[inline]
    pub fn present<'b>(&self, held: &'b [u8]) -> Option<&'b [u8]> {
        match self.optional() {
            true => held.strip_prefix(&[1]),
            false => Some(held),
        }
    }

    #[inline]
    pub fn value_type(&self) -> Result<ValueType, SpecError> {
        self.value_type.get()
    }

    /// The unit of an amount display, or `ValueRef::None` for a plain one.
    #[inline]
    pub fn amount_mint(&self) -> Result<ValueRef, SpecError> {
        self.display.get()?.amount_mint()
    }
}

impl OutputV1 {
    #[cfg(not(target_os = "solana"))]
    pub fn new(name: Text, value_type: ValueType, optional: bool, display: Display) -> Self {
        let flags = OutputFlags::empty().with(OutputFlags::OPTIONAL, optional);

        Self { name, value_type: Checked::new(value_type), flags, display: Checked::new(display) }
    }

    #[inline]
    pub fn value_type(&self) -> Result<ValueType, SpecError> {
        self.value_type.get()
    }

    pub fn optional(&self) -> bool {
        self.flags.contains(OutputFlags::OPTIONAL)
    }

    /// The unit of an amount display, or `ValueRef::None` for a plain one.
    #[inline]
    pub fn amount_mint(&self) -> Result<ValueRef, SpecError> {
        self.display.get()?.amount_mint()
    }
}

/// The kind of the suggestions for one input, such as `kamino.vault`, or the kind of one output,
/// such as a multisig that the intent creates.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct InputKindV1 {
    pub of: Checked<InputOrOutput, 2>,
    pub kind: Text,
}

/// An input or an output of the interface.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum InputOrOutput {
    Input(Index<Inputs>) = 0,
    Output(Index<Outputs>) = 1,
}

const _: () = assert!(core::mem::size_of::<InputOrOutput>() == 2);

impl MeasuredOutputV1 {
    pub fn value_type(&self) -> Result<ValueType, SpecError> {
        self.value_type.get()
    }

    /// The unit of an amount display, or `ValueRef::None` for a plain one.
    pub fn amount_mint(&self) -> Result<ValueRef, SpecError> {
        self.display.get()?.amount_mint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn layouts_are_pinned() {
        assert_eq!(size_of::<InputV1>(), 10);
        assert_eq!(size_of::<OutputV1>(), 10);
        assert_eq!(size_of::<MeasuredOutputV1>(), 9);
        assert_eq!(size_of::<InputKindV1>(), 6);
    }

    #[test]
    fn the_rank_flags_are_pinned() {
        assert_eq!([InputFlags::RANK_HIGHER, InputFlags::RANK_LOWER].map(InputFlags::bits), [8, 16]);
    }

    mod properties {
        use super::super::*;
        use proptest::prelude::*;

        proptest! {
            #[test]
            fn arbitrary_flags_never_panic(flags in any::<u8>()) {
                let input = InputV1 { flags: InputFlags::from_bits(flags), ..InputV1::default() };

                let _ = input.rank();
            }

            #[test]
            fn a_rank_round_trips(higher in any::<bool>(), flags in 0u8..8) {
                let rank = if higher { Rank::Higher } else { Rank::Lower };
                let input = InputV1 { flags: InputFlags::from_bits(flags), ..InputV1::default() }.ranked(rank);

                prop_assert_eq!(input.rank(), Ok(Some(rank)));
                prop_assert_eq!(input.flags.bits() & 7, flags);
            }
        }
    }
}
