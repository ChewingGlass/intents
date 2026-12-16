//! The pool and the address table that a compile fills before the derived builder lays out the
//! document.
//!
//! An offset or an index that does not fit its field marks the pool or the table as overflowed,
//! and it then returns [`Overflow`] in place of its entries. A value that does not fit therefore
//! never reaches a document, whichever limit the compiler forgets to check.

use intents_spec::layout::ImplementationAddresses;
use intents_spec::{Address, Range, Text};

pub use intents_spec::layout::Overflow;

/// The first overflow.
#[derive(Clone, Copy, Debug, Default)]
struct Overflowed(Option<Overflow>);

impl Overflowed {
    fn u8(&mut self, value: usize, field: &'static str) -> u8 {
        u8::try_from(value).unwrap_or_else(|_| {
            self.0 = self.0.or(Some(Overflow(field)));
            0
        })
    }

    fn u16(&mut self, value: usize, field: &'static str) -> u16 {
        u16::try_from(value).unwrap_or_else(|_| {
            self.0 = self.0.or(Some(Overflow(field)));
            0
        })
    }
}

#[derive(Debug, Default)]
pub struct Pool {
    bytes: Vec<u8>,
    overflowed: Overflowed,
}

impl Pool {
    pub fn add(&mut self, bytes: &[u8]) -> Text {
        let text = Text::new(
            self.overflowed.u16(self.bytes.len(), "a pool offset"),
            self.overflowed.u16(bytes.len(), "a pool length"),
        );
        self.bytes.extend_from_slice(bytes);

        text
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// The pool's bytes, or the first offset or length that did not fit.
    pub fn bytes(&self) -> Result<&[u8], Overflow> {
        self.overflowed.0.map_or(Ok(&self.bytes), Err)
    }
}

/// The addresses table. An address that is already in the table keeps its index.
#[derive(Debug, Default)]
pub struct AddressTable {
    addresses: Vec<Address>,
    overflowed: Overflowed,
}

impl AddressTable {
    pub fn index(&mut self, address: Address) -> u8 {
        let index = self.addresses.iter().position(|known| *known == address).unwrap_or_else(|| {
            self.addresses.push(address);
            self.addresses.len().saturating_sub(1)
        });

        self.overflowed.u8(index, "an address index")
    }

    /// Appends `addresses` as one run, even when some are already in the table, and returns the run.
    /// `invokesOnly` names its programs as a range, so its addresses must be consecutive.
    pub fn push_run(&mut self, addresses: &[Address]) -> Range<ImplementationAddresses> {
        let first = self.overflowed.u8(self.addresses.len(), "an address index");
        self.addresses.extend_from_slice(addresses);

        Range::new(first, self.overflowed.u8(addresses.len(), "a run of addresses"))
    }

    pub fn as_slice(&self) -> &[Address] {
        &self.addresses
    }

    /// The table, or the first index that did not fit.
    pub fn entries(&self) -> Result<&[Address], Overflow> {
        self.overflowed.0.map_or(Ok(&self.addresses), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_keeps_its_first_index() {
        let mut table = AddressTable::default();

        assert_eq!(table.index(Address([1; 32])), 0);
        assert_eq!(table.index(Address([2; 32])), 1);
        assert_eq!(table.index(Address([1; 32])), 0);
    }
}
