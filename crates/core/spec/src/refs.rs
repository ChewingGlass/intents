use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use crate::layout::{
    Accounts, Addresses, ImplementationAddresses, ImplementationInputs, ImplementationLiterals, Index, Inputs,
    Literals, Outputs, Zero, Zero1,
};
use crate::template::PayerRole;
use crate::PodU16;

/// A byte range of a document, such as its pool. An entry names bytes of the pool with a `Text`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct PoolRefV1 {
    pub offset: PodU16,
    pub len: PodU16,
}

/// The bytes of a `Table`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct TableRefV1 {
    pub offset: PodU16,
    pub count: u8,
}

/// The bytes of a `Range`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct RangeV1 {
    pub first: u8,
    pub count: u8,
}

/// A value that an entry names. Each variant holds an index into the table that it names, so a
/// reader cannot read one table through the index of another. A table of the implementation has
/// its own variant, such as `ImplementationAddress`, because an index of the interface's table
/// must not read the implementation's. An entry stores it as `Checked<ValueRef, 2>`, and a new
/// source is a new variant.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum ValueRef {
    None(Zero1) = 0,
    Input(Index<Inputs>) = 1,
    Output(Index<Outputs>) = 2,
    Payer(PayerRole) = 3,
    Account(Index<Accounts>) = 4,
    Address(Index<Addresses>) = 5,
    Literal(Index<Literals>) = 6,
    /// The canonical bumps that a builder derives its program addresses with, in borsh. Only a
    /// program recipe's builder call names it.
    Bumps(Zero1) = 7,
    /// The version account of the interface of the stated intent at this input of the interface.
    IntentInterface(Index<Inputs>) = 8,
    /// The version account of the implementation of the stated intent at this input of the interface.
    IntentImplementation(Index<Inputs>) = 9,
    /// The stated intent's build, in borsh, which only a program recipe's builder call names
    /// (`{builder.intent}`). The planner builds it, and the builder checks it.
    StatedBuild(Zero1) = 10,
    /// An input that the implementation declares. The intent holds it after the interface's inputs.
    ImplementationInput(Index<ImplementationInputs>) = 11,
    ImplementationAddress(Index<ImplementationAddresses>) = 12,
    ImplementationLiteral(Index<ImplementationLiterals>) = 13,
}

const _: () = assert!(core::mem::size_of::<ValueRef>() == 2);

impl Default for ValueRef {
    fn default() -> Self {
        Self::NONE
    }
}

/// The input table that a value names: the interface's, or the implementation's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputTable {
    Interface,
    Implementation,
}

impl ValueRef {
    pub const NONE: Self = Self::None(Zero1(Zero::Zero));
    pub const BUMPS: Self = Self::Bumps(Zero1(Zero::Zero));
    pub const STATED_BUILD: Self = Self::StatedBuild(Zero1(Zero::Zero));

    pub fn is_none(&self) -> bool {
        matches!(self, Self::None(_))
    }

    pub fn input(&self) -> Option<Index<Inputs>> {
        let Self::Input(input) = *self else { return None };

        Some(input)
    }

    pub fn output(&self) -> Option<Index<Outputs>> {
        let Self::Output(output) = *self else { return None };

        Some(output)
    }

    pub fn account(&self) -> Option<Index<Accounts>> {
        let Self::Account(account) = *self else { return None };

        Some(account)
    }

    /// Whether the value names a literal of either document.
    pub fn is_literal(&self) -> bool {
        matches!(self, Self::Literal(_) | Self::ImplementationLiteral(_))
    }

    pub fn implementation_literal(&self) -> Option<Index<ImplementationLiterals>> {
        let Self::ImplementationLiteral(literal) = *self else { return None };

        Some(literal)
    }

    pub fn literal(&self) -> Option<Index<Literals>> {
        let Self::Literal(literal) = *self else { return None };

        Some(literal)
    }

    /// The input table that the value names, or `None` when it names no input.
    pub fn input_table(&self) -> Option<InputTable> {
        self.input_ref().map(InputRef::table)
    }

    /// The input that the value names, or `None` when it names no input.
    pub fn input_ref(&self) -> Option<InputRef> {
        match *self {
            Self::Input(input) => Some(InputRef::Interface(input)),
            Self::ImplementationInput(input) => Some(InputRef::Implementation(input)),
            Self::None(_)
            | Self::Output(_)
            | Self::Payer(_)
            | Self::Account(_)
            | Self::Address(_)
            | Self::ImplementationAddress(_)
            | Self::Literal(_)
            | Self::ImplementationLiteral(_)
            | Self::Bumps(_)
            | Self::IntentInterface(_)
            | Self::IntentImplementation(_)
            | Self::StatedBuild(_) => None,
        }
    }
}

/// An input that a value names: an input of the interface, or one that the implementation declares.
/// Its codes are those of `ValueRef`, so its two stored bytes are the `ValueRef` of the input.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum InputRef {
    Interface(Index<Inputs>) = 1,
    Implementation(Index<ImplementationInputs>) = 11,
}

const _: () = assert!(core::mem::size_of::<InputRef>() == 2);

impl From<InputRef> for ValueRef {
    fn from(input: InputRef) -> Self {
        match input {
            InputRef::Interface(input) => Self::Input(input),
            InputRef::Implementation(input) => Self::ImplementationInput(input),
        }
    }
}

impl InputRef {
    pub fn table(self) -> InputTable {
        match self {
            Self::Interface(_) => InputTable::Interface,
            Self::Implementation(_) => InputTable::Implementation,
        }
    }

    /// The index of the input in its own table.
    pub fn index(self) -> u8 {
        match self {
            Self::Interface(input) => input.into(),
            Self::Implementation(input) => input.into(),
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
    pub fn allows(self, value: ValueRef) -> bool {
        match value {
            ValueRef::Input(_) => {
                matches!(self, Self::InputBound | Self::ComputeValue | Self::EventProgram | Self::Balance)
            }
            ValueRef::ImplementationInput(_) => self == Self::ComputeValue,
            ValueRef::Output(_) => self == Self::Balance,
            ValueRef::Account(_) => matches!(self, Self::ComputeValue | Self::Program),
            ValueRef::Address(_) | ValueRef::ImplementationAddress(_) => {
                matches!(self, Self::ComputeValue | Self::Program | Self::EventProgram | Self::Balance)
            }
            ValueRef::Literal(_) | ValueRef::ImplementationLiteral(_) => {
                matches!(self, Self::InputBound | Self::ComputeValue)
            }
            ValueRef::None(_)
            | ValueRef::Payer(_)
            | ValueRef::Bumps(_)
            | ValueRef::IntentInterface(_)
            | ValueRef::IntentImplementation(_)
            | ValueRef::StatedBuild(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Checked;
    use crate::SpecError;

    #[test]
    fn value_ref_decodes_its_source() {
        let read = |bytes| Checked::<ValueRef, 2>::from_bytes(bytes).get();

        assert_eq!(read([3, 1]), Ok(ValueRef::Payer(PayerRole::Rent)));
        assert_eq!(read([11, 0]), Ok(ValueRef::ImplementationInput(Index::new(0))));
        assert_eq!(read([14, 0]), Err(SpecError::BadCode));
        assert_eq!(read([3, 2]), Err(SpecError::BadCode));
        assert_eq!(read([0, 1]), Err(SpecError::BadCode));
    }

    #[test]
    fn value_ref_codes_are_pinned() {
        let codes = [
            ValueRef::NONE,
            ValueRef::Input(Index::new(0)),
            ValueRef::Output(Index::new(0)),
            ValueRef::Payer(PayerRole::Fee),
            ValueRef::Account(Index::new(0)),
            ValueRef::Address(Index::new(0)),
            ValueRef::Literal(Index::new(0)),
            ValueRef::BUMPS,
            ValueRef::IntentInterface(Index::new(0)),
            ValueRef::IntentImplementation(Index::new(0)),
            ValueRef::STATED_BUILD,
            ValueRef::ImplementationInput(Index::new(0)),
            ValueRef::ImplementationAddress(Index::new(0)),
            ValueRef::ImplementationLiteral(Index::new(0)),
        ]
        .map(|value| Checked::<ValueRef, 2>::new(value).to_bytes());

        assert_eq!(codes, core::array::from_fn(|code| [u8::try_from(code).unwrap(), 0]));
    }

    #[test]
    fn an_input_ref_stores_the_bytes_of_its_value_ref() {
        let inputs = [InputRef::Interface(Index::new(3)), InputRef::Implementation(Index::new(5))];

        inputs.into_iter().for_each(|input| {
            let stored = Checked::<InputRef, 2>::new(input).to_bytes();

            assert_eq!(stored, Checked::<ValueRef, 2>::new(input.into()).to_bytes());
            assert_eq!(ValueRef::from(input).input_ref(), Some(input));
        });
    }
}
