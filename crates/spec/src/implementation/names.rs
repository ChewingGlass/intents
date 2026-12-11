//! The names of an implementation (`DESIGN.md`, 4.5): addresses that the implementation derives, each
//! with a label that a message prints in place of the address, such as `the multisig's vault 0`.
//!
//! A name's address is a value, such as `{accounts.vault}`, or a program address. Its label is a
//! template that names only inputs. A program that renders the message derives each address itself,
//! so a label comes from the approved document and never from the caller.

use bytemuck::{Pod, Zeroable};

use super::account::AddressSource;
use super::view::Implementation;
use super::wire::AccountV1;
use crate::{PoolRefV1, SpecError};

/// `source` and `payload` hold the address as an account's do (`AccountV1`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct NameV1 {
    pub label: PoolRefV1,
    pub source: u8,
    pub payload: [u8; 6],
}

impl NameV1 {
    /// Encodes a name. `address` decodes back to the same source.
    #[cfg(not(target_os = "solana"))]
    pub fn new(label: PoolRefV1, address: AddressSource) -> Self {
        let account = AccountV1::new(PoolRefV1::default(), false, false, address);

        Self { label, source: account.source, payload: account.payload }
    }

    /// A value or a program address. Any other source is refused.
    pub fn address(&self) -> Result<AddressSource, SpecError> {
        let account = AccountV1 { name: PoolRefV1::default(), flags: 0, source: self.source, payload: self.payload };

        match account.address()? {
            source @ (AddressSource::Value(_) | AddressSource::Pda { .. }) => Ok(source),
            AddressSource::Static { .. } | AddressSource::Ata { .. } | AddressSource::AccountBytes { .. } => {
                Err(SpecError::BadCode)
            }
        }
    }
}

impl<'a> Implementation<'a> {
    pub fn names(&self) -> Result<&'a [NameV1], SpecError> {
        self.table(self.fixed().names)
    }

    /// The label of a name, rendered with the intent's inputs and outputs.
    pub fn name_label(&self, name: &NameV1) -> Result<crate::template::Template<'a>, SpecError> {
        let label = self.text(name.label)?;

        Ok(crate::template::Template::unchecked(label, crate::template::TemplateScope::VALUES))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RangeV1, ValueRef, ValueSource};

    #[test]
    fn a_name_is_a_value_or_a_program_address() {
        let label = PoolRefV1::default();
        let account = AddressSource::Value(ValueRef { source: ValueSource::Account, index: 2 });
        let pda = AddressSource::Pda {
            program: ValueRef { source: ValueSource::Address, index: 0 },
            seeds: RangeV1 { first: 1, count: 4 },
        };

        assert_eq!(NameV1::new(label, account).address(), Ok(account));
        assert_eq!(NameV1::new(label, pda).address(), Ok(pda));
        assert_eq!(NameV1::new(label, AddressSource::Static { address: 0 }).address(), Err(SpecError::BadCode));
        assert_eq!(core::mem::size_of::<NameV1>(), 11);
    }
}
