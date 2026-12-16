use bytemuck::{Pod, Zeroable};

use crate::code::wire_code;
use crate::{PodU16, SpecError};

/// A byte range of the pool, from the start of the pool.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct PoolRefV1 {
    pub offset: PodU16,
    pub len: PodU16,
}

/// A table of `count` fixed-size entries, from the start of the document.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct TableRefV1 {
    pub offset: PodU16,
    pub count: u8,
}

/// A run of `count` entries of another table, starting at `first`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct RangeV1 {
    pub first: u8,
    pub count: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ValueRefV1 {
    pub source: u8,
    pub index: u8,
}

wire_code! {
    pub enum ValueSource {
        None = 0,
        Input = 1,
        Output = 2,
        /// Index `0` is the fee payer and `1` is the rent payer.
        Payer = 3,
        Account = 4,
        Address = 5,
        Literal = 6,
        /// The canonical bumps that a builder derives its program addresses with, in borsh. Only
        /// a program recipe's builder call names it, at index `0`.
        Bumps = 7,
        /// The version account of the interface of the stated intent at input `index`.
        IntentInterface = 8,
        /// The version account of the implementation of the stated intent at input `index`.
        IntentImplementation = 9,
        /// The stated intent's build, in borsh, which only a program recipe's builder call names,
        /// at index `0` (`{builder.intent}`). The planner builds it, and the builder checks it.
        StatedBuild = 10,
        /// An input that the implementation declares, by its place in the
        /// implementation's input table. The intent holds it after the interface's inputs.
        ImplementationInput = 11,
    }
}

/// The input table that a value names: the interface's, or the implementation's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputTable {
    Interface,
    Implementation,
}

impl ValueSource {
    /// The input table that a value of this source names, or `None` when it names no input.
    pub fn input_table(self) -> Option<InputTable> {
        match self {
            Self::Input => Some(InputTable::Interface),
            Self::ImplementationInput => Some(InputTable::Implementation),
            Self::None
            | Self::Output
            | Self::Payer
            | Self::Account
            | Self::Address
            | Self::Literal
            | Self::Bumps
            | Self::IntentInterface
            | Self::IntentImplementation
            | Self::StatedBuild => None,
        }
    }
}

/// A place in a document that names a value, which allows only some sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The bound of an interface input's source.
    InputBound,
    /// A compute `Value` node.
    ComputeValue,
    /// A funder slot's program, an account kind's owner, or the program of the stated signers.
    Program,
    EventProgram,
    /// The owner or the mint of a landed balance, which is known after the intent lands.
    Balance,
}

impl Place {
    /// The one table of the sources that each place allows, so a new source breaks only this match.
    pub fn allows(self, source: ValueSource) -> bool {
        match source {
            ValueSource::Input => {
                matches!(self, Self::InputBound | Self::ComputeValue | Self::EventProgram | Self::Balance)
            }
            ValueSource::ImplementationInput => self == Self::ComputeValue,
            ValueSource::Output => self == Self::Balance,
            ValueSource::Account => matches!(self, Self::ComputeValue | Self::Program),
            ValueSource::Address => {
                matches!(self, Self::ComputeValue | Self::Program | Self::EventProgram | Self::Balance)
            }
            ValueSource::Literal => matches!(self, Self::InputBound | Self::ComputeValue),
            ValueSource::None
            | ValueSource::Payer
            | ValueSource::Bumps
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::StatedBuild => false,
        }
    }
}

/// A decoded `ValueRefV1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueRef {
    pub source: ValueSource,
    pub index: u8,
}

impl TryFrom<ValueRefV1> for ValueRef {
    type Error = SpecError;

    fn try_from(wire: ValueRefV1) -> Result<Self, Self::Error> {
        Ok(Self { source: ValueSource::try_from(wire.source)?, index: wire.index })
    }
}

impl From<ValueRef> for ValueRefV1 {
    fn from(value: ValueRef) -> Self {
        Self { source: value.source.into(), index: value.index }
    }
}

impl ValueRef {
    #[cfg(not(target_os = "solana"))]
    pub(crate) fn to_bytes(self) -> [u8; 2] {
        [self.source.into(), self.index]
    }

    pub(crate) fn from_bytes(bytes: [u8; 2]) -> Result<Self, SpecError> {
        let [source, index] = bytes;

        Self::try_from(ValueRefV1 { source, index })
    }
}

impl RangeV1 {
    /// The entries `first..end` of a table, when both fit a `u8`.
    #[cfg(not(target_os = "solana"))]
    pub fn try_new(first: usize, end: usize) -> Result<Self, SpecError> {
        let count = end.checked_sub(first).ok_or(SpecError::OutOfBounds)?;
        let narrow = |value: usize| u8::try_from(value).map_err(|_| SpecError::OutOfBounds);

        Ok(Self { first: narrow(first)?, count: narrow(count)? })
    }

    /// The range as indexes of a table with `len` entries.
    pub(crate) fn within(self, len: usize) -> Result<core::ops::Range<usize>, SpecError> {
        let start = usize::from(self.first);
        let end = start.checked_add(usize::from(self.count)).ok_or(SpecError::OutOfBounds)?;

        if end > len {
            return Err(SpecError::OutOfBounds);
        }

        Ok(start..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_ref_decodes_its_source() {
        let value = ValueRef::from_bytes([3, 1]).unwrap();

        assert_eq!(value, ValueRef { source: ValueSource::Payer, index: 1 });
        assert_eq!(ValueRef::from_bytes([11, 0]), Ok(ValueRef { source: ValueSource::ImplementationInput, index: 0 }));
        assert_eq!(ValueRef::from_bytes([12, 0]), Err(SpecError::BadCode));
    }

    #[test]
    fn value_source_codes_are_pinned() {
        let codes = [
            ValueSource::None,
            ValueSource::Input,
            ValueSource::Output,
            ValueSource::Payer,
            ValueSource::Account,
            ValueSource::Address,
            ValueSource::Literal,
            ValueSource::Bumps,
            ValueSource::IntentInterface,
            ValueSource::IntentImplementation,
            ValueSource::StatedBuild,
            ValueSource::ImplementationInput,
        ]
        .map(u8::from);

        assert_eq!(codes, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    }

    #[test]
    fn a_range_fits_its_two_bytes_or_fails() {
        assert_eq!(RangeV1::try_new(3, 5), Ok(RangeV1 { first: 3, count: 2 }));
        assert_eq!(RangeV1::try_new(255, 256), Ok(RangeV1 { first: 255, count: 1 }));
        assert_eq!(RangeV1::try_new(256, 257), Err(SpecError::OutOfBounds));
        assert_eq!(RangeV1::try_new(0, 256), Err(SpecError::OutOfBounds));
        assert_eq!(RangeV1::try_new(5, 3), Err(SpecError::OutOfBounds));
    }

    #[test]
    fn range_stays_inside_its_table() {
        assert_eq!(RangeV1 { first: 1, count: 2 }.within(3), Ok(1..3));
        assert_eq!(RangeV1 { first: 2, count: 2 }.within(3), Err(SpecError::OutOfBounds));
    }
}
