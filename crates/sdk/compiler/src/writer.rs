//! The pool, the address table and the literals table that a compile fills before the derived
//! builder lays out the document.
//!
//! An offset or an index that does not fit its field marks the pool or the table as overflowed,
//! and it then returns [`Overflow`] in place of its entries. A value that does not fit therefore
//! never reaches a document, whichever limit the compiler forgets to check.

use intents_spec::wire::ImplementationAddresses;
use intents_spec::{Address, BaseType, LiteralV1, Range, Text, ValueType};

pub use intents_spec::wire::Overflow;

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

/// The literals table, with the value of each `u128` amount that a compute node can reuse.
#[derive(Debug, Default)]
pub struct LiteralTable {
    entries: Vec<LiteralV1>,
    amounts: Vec<Option<u128>>,
}

impl LiteralTable {
    /// Appends a literal, and returns its index. A later `amount` does not reuse it.
    pub fn push(&mut self, pool: &mut Pool, value_type: ValueType, bytes: &[u8]) -> usize {
        self.append(pool, value_type, bytes, None)
    }

    /// The index of a `u128` amount. An amount that this function added before keeps its index.
    pub fn amount(&mut self, pool: &mut Pool, value: u128) -> usize {
        let held = self.amounts.iter().position(|known| *known == Some(value));
        let u128 = ValueType { base: BaseType::U128, array: false };

        held.unwrap_or_else(|| self.append(pool, u128, &value.to_le_bytes(), Some(value)))
    }

    fn append(&mut self, pool: &mut Pool, value_type: ValueType, bytes: &[u8], amount: Option<u128>) -> usize {
        self.entries.push(LiteralV1 { value_type: value_type.into(), bytes: pool.add(bytes) });
        self.amounts.push(amount);

        self.entries.len().saturating_sub(1)
    }

    pub fn entries(&self) -> &[LiteralV1] {
        &self.entries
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

    #[test]
    fn an_amount_keeps_its_index_and_a_pushed_literal_is_not_reused() {
        let mut pool = Pool::default();
        let mut literals = LiteralTable::default();
        let u128 = ValueType { base: BaseType::U128, array: false };

        assert_eq!(literals.push(&mut pool, u128, &5u128.to_le_bytes()), 0);
        assert_eq!(literals.amount(&mut pool, 5), 1);
        assert_eq!(literals.amount(&mut pool, 7), 2);
        assert_eq!(literals.amount(&mut pool, 5), 1);
        assert_eq!(literals.entries().len(), 3);
    }
}
