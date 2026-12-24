use bytemuck::{CheckedBitPattern, NoUninit};

use crate::wire::code::wire_code;
use crate::wire::{
    Accounts, Addresses, ImplementationAddresses, ImplementationInputs, ImplementationLiterals, Index, Inputs,
    Literals, Outputs, Zero1,
};
use crate::InputOrOutput;

wire_code! {
    /// The payer that a `ValueRef::Payer` names.
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum PayerRole {
        Fee = 0,
        Rent = 1,
    }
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
    /// The bytes stated to a builder in borsh, the signing count then the builder's choices. Only a
    /// program recipe's builder call names it (`{builder.bumps}`).
    Bumps(Zero1) = 7,
    /// The nested call of the step, in borsh, which only a program recipe's builder call names
    /// (`{builder.nestedCall}`).
    NestedCall(Zero1) = 10,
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
    pub const NONE: Self = Self::None(Zero1::ZERO);
    pub const BUMPS: Self = Self::Bumps(Zero1::ZERO);
    pub const NESTED_CALL: Self = Self::NestedCall(Zero1::ZERO);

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

    /// The input or the output of the interface that the value names, or `None` when it names
    /// neither.
    pub fn input_or_output(&self) -> Option<InputOrOutput> {
        match *self {
            Self::Input(input) => Some(InputOrOutput::Input(input)),
            Self::Output(output) => Some(InputOrOutput::Output(output)),
            Self::None(_)
            | Self::Payer(_)
            | Self::Account(_)
            | Self::Address(_)
            | Self::ImplementationAddress(_)
            | Self::Literal(_)
            | Self::ImplementationLiteral(_)
            | Self::Bumps(_)
            | Self::ImplementationInput(_)
            | Self::NestedCall(_) => None,
        }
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
            | Self::NestedCall(_) => None,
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
}

/// A place in a document that names a value, which allows only some sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The bound of an interface input's source.
    InputBound,
    /// A funder slot's program, an account kind's owner, or the program of the stated signers or
    /// of the stored message.
    Program,
    /// The owner or the mint of a landed balance, which is known after the intent lands.
    Balance,
}

impl Place {
    /// The one table of the sources that each place allows, so a new source breaks only this match.
    pub fn allows(self, value: ValueRef) -> bool {
        match value {
            ValueRef::Input(_) => matches!(self, Self::InputBound | Self::Balance),
            ValueRef::Output(_) => self == Self::Balance,
            ValueRef::Account(_) => self == Self::Program,
            ValueRef::Address(_) | ValueRef::ImplementationAddress(_) => matches!(self, Self::Program | Self::Balance),
            ValueRef::Literal(_) | ValueRef::ImplementationLiteral(_) => self == Self::InputBound,
            ValueRef::None(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::Payer(_)
            | ValueRef::Bumps(_)
            | ValueRef::NestedCall(_) => false,
        }
    }
}

/// A value that names an address: an address input or output, a payer, an account, or an entry of
/// an address table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressRef {
    Input(InputRef),
    Output(Index<Outputs>),
    Payer(PayerRole),
    Account(Index<Accounts>),
    Address(Index<Addresses>),
    ImplementationAddress(Index<ImplementationAddresses>),
}

/// A value that names an amount: an unsigned integer input or output, or a literal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmountRef {
    Input(InputRef),
    Output(Index<Outputs>),
    Literal(Index<Literals>),
    ImplementationLiteral(Index<ImplementationLiterals>),
}

/// What a compute `Value` node reads: an input, a literal of the implementation, or a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComputeSource {
    Input(InputRef),
    Literal(Index<ImplementationLiterals>),
    Key(AddressRef),
}

impl ValueRef {
    /// The value as an address, or `None` for a source that names no address.
    pub fn address_ref(self) -> Option<AddressRef> {
        match self {
            Self::Input(input) => Some(AddressRef::Input(InputRef::Interface(input))),
            Self::ImplementationInput(input) => Some(AddressRef::Input(InputRef::Implementation(input))),
            Self::Output(output) => Some(AddressRef::Output(output)),
            Self::Payer(role) => Some(AddressRef::Payer(role)),
            Self::Account(account) => Some(AddressRef::Account(account)),
            Self::Address(address) => Some(AddressRef::Address(address)),
            Self::ImplementationAddress(address) => Some(AddressRef::ImplementationAddress(address)),
            Self::None(_)
            | Self::Literal(_)
            | Self::ImplementationLiteral(_)
            | Self::Bumps(_)
            | Self::NestedCall(_) => None,
        }
    }

    /// The value as an amount, or `None` for a source that names no amount.
    pub fn amount_ref(self) -> Option<AmountRef> {
        match self {
            Self::Input(input) => Some(AmountRef::Input(InputRef::Interface(input))),
            Self::ImplementationInput(input) => Some(AmountRef::Input(InputRef::Implementation(input))),
            Self::Output(output) => Some(AmountRef::Output(output)),
            Self::Literal(literal) => Some(AmountRef::Literal(literal)),
            Self::ImplementationLiteral(literal) => Some(AmountRef::ImplementationLiteral(literal)),
            Self::None(_)
            | Self::Payer(_)
            | Self::Account(_)
            | Self::Address(_)
            | Self::ImplementationAddress(_)
            | Self::Bumps(_)
            | Self::NestedCall(_) => None,
        }
    }

    /// The value as a compute source, or `None` for a source that a compute node cannot read.
    pub fn compute_source(self) -> Option<ComputeSource> {
        match self {
            Self::Input(_) | Self::ImplementationInput(_) => self.input_ref().map(ComputeSource::Input),
            Self::ImplementationLiteral(literal) => Some(ComputeSource::Literal(literal)),
            Self::Account(_) | Self::Address(_) | Self::ImplementationAddress(_) => {
                self.address_ref().map(ComputeSource::Key)
            }
            Self::None(_)
            | Self::Literal(_)
            | Self::Output(_)
            | Self::Payer(_)
            | Self::Bumps(_)
            | Self::NestedCall(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Checked;
    use crate::SpecError;

    #[test]
    fn a_compute_node_reads_no_interface_literal_output_or_payer() {
        let refused =
            [ValueRef::Literal(Index::new(0)), ValueRef::Output(Index::new(0)), ValueRef::Payer(PayerRole::Fee)];
        let read = [
            ValueRef::Input(Index::new(0)),
            ValueRef::ImplementationLiteral(Index::new(0)),
            ValueRef::Account(Index::new(0)),
        ];

        assert!(refused.iter().all(|value| value.compute_source().is_none()));
        assert!(read.iter().all(|value| value.compute_source().is_some()));
    }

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
            (ValueRef::NONE, 0),
            (ValueRef::Input(Index::new(0)), 1),
            (ValueRef::Output(Index::new(0)), 2),
            (ValueRef::Payer(PayerRole::Fee), 3),
            (ValueRef::Account(Index::new(0)), 4),
            (ValueRef::Address(Index::new(0)), 5),
            (ValueRef::Literal(Index::new(0)), 6),
            (ValueRef::BUMPS, 7),
            (ValueRef::NESTED_CALL, 10),
            (ValueRef::ImplementationInput(Index::new(0)), 11),
            (ValueRef::ImplementationAddress(Index::new(0)), 12),
            (ValueRef::ImplementationLiteral(Index::new(0)), 13),
        ];

        for (value, code) in codes {
            assert_eq!(Checked::<ValueRef, 2>::new(value).to_bytes(), [code, 0]);
        }
    }

    #[test]
    fn only_an_input_or_an_output_narrows_to_one() {
        let narrowed = [ValueRef::Input(Index::new(2)), ValueRef::Output(Index::new(1)), ValueRef::BUMPS]
            .map(|value| value.input_or_output());

        assert_eq!(
            narrowed,
            [Some(InputOrOutput::Input(Index::new(2))), Some(InputOrOutput::Output(Index::new(1))), None]
        );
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
