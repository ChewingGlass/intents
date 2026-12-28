//! The names of an implementation (`DESIGN.md`, 4.5): addresses that the implementation derives, each
//! with a label that a message prints in place of the address, such as `the multisig's vault 0`.
//!
//! A name's address is a value, such as `{accounts.vault}`, or a program address. Its label is a
//! template that names only inputs. A program that renders the message derives each address itself,
//! so a label comes from the approved document and never from the caller.

use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use super::account::AddressSource;
use super::view::Implementation;
use crate::wire::{Checked, Range, Seeds, Zero2};
use crate::{SpecError, Text, ValueRef};

/// The address of a name, as a name stores it.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum NameAddress {
    Value { value: ValueRef, zero: Zero2 } = 1,
    Pda { program: ValueRef, seeds: Range<Seeds> } = 2,
}

const _: () = assert!(core::mem::size_of::<NameAddress>() == 5);

impl NameAddress {
    pub fn value(value: ValueRef) -> Self {
        Self::Value { value, zero: Zero2::default() }
    }
}

/// An account address of a value or a program address. Any other source is refused.
impl TryFrom<AddressSource> for NameAddress {
    type Error = SpecError;

    fn try_from(source: AddressSource) -> Result<Self, SpecError> {
        match source {
            AddressSource::Value { value, .. } => Ok(Self::value(value)),
            AddressSource::Pda { program, seeds, .. } => Ok(Self::Pda { program, seeds }),
            AddressSource::Static { .. } | AddressSource::Ata { .. } | AddressSource::AccountBytes { .. } => {
                Err(SpecError::BadCode)
            }
        }
    }
}

impl From<NameAddress> for AddressSource {
    fn from(address: NameAddress) -> Self {
        match address {
            NameAddress::Value { value, .. } => Self::value(value),
            NameAddress::Pda { program, seeds } => Self::pda(program, seeds),
        }
    }
}

/// A message prints `label` in place of the address that `address` derives.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct NameV1 {
    pub label: Text,
    pub address: Checked<NameAddress, 5>,
}

impl NameV1 {
    pub fn new(label: Text, address: NameAddress) -> Self {
        Self { label, address: Checked::new(address) }
    }

    pub fn address(&self) -> Result<NameAddress, SpecError> {
        self.address.get()
    }
}

impl<'a> Implementation<'a> {
    /// The label of a name, rendered with the intent's inputs and outputs.
    pub fn name_label(&self, name: &NameV1) -> Result<crate::template::Template<'a>, SpecError> {
        let label = self.text(name.label)?;

        Ok(crate::template::Template::unchecked(label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Index;

    #[test]
    fn a_name_is_a_value_or_a_program_address() {
        let account = AddressSource::value(ValueRef::Account(Index::new(2)));
        let pda = AddressSource::pda(ValueRef::ImplementationAddress(Index::new(0)), Range::new(1, 4));

        assert_eq!(NameAddress::try_from(account).map(AddressSource::from), Ok(account));
        assert_eq!(NameAddress::try_from(pda).map(AddressSource::from), Ok(pda));
        assert_eq!(NameAddress::try_from(AddressSource::static_address(Index::new(0))), Err(SpecError::BadCode));
        assert_eq!(core::mem::size_of::<NameV1>(), 9);
    }
}
