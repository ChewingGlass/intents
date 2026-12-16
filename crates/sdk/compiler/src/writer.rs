//! Lays out a document: the fixed part, then each table in the order that the caller adds it, then
//! the pool.
//!
//! An offset, a count, or an index that does not fit its field marks the writer as overflowed, and
//! [`Writer::finish`] then returns [`Overflow`] in place of the bytes. A value that does not fit
//! therefore never reaches a document, whichever limit the compiler forgets to check.

use bytemuck::{bytes_of, cast_slice, Pod};

use intents_spec::layout::ImplementationAddresses;
use intents_spec::wire::{DocumentHeaderV1, DocumentKind, PodU16, PoolRefV1};
use intents_spec::{Address, Range, Table, Text};

pub use intents_spec::layout::Overflow;

/// The first overflow, which [`Writer::finish`] reports.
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

pub struct Writer {
    bytes: Vec<u8>,
    fixed_len: usize,
    overflowed: Overflowed,
}

impl Writer {
    pub fn new<Fixed: Pod>() -> Self {
        let fixed_len = core::mem::size_of::<Fixed>();

        Self { bytes: vec![0; fixed_len], fixed_len, overflowed: Overflowed::default() }
    }

    pub fn table<T: bytemuck::NoUninit>(&mut self, entries: &[T]) -> Table<T> {
        let table = Table::new(
            self.overflowed.u16(self.bytes.len(), "a table offset"),
            self.overflowed.u8(entries.len(), "a table's count"),
        );
        self.bytes.extend_from_slice(cast_slice(entries));

        table
    }

    /// The addresses table, and any index of it that did not fit.
    pub fn addresses(&mut self, addresses: &AddressTable) -> Table<Address> {
        self.overflowed.0 = self.overflowed.0.or(addresses.overflowed.0);

        self.table(&addresses.addresses)
    }

    /// The pool, and any offset into it that did not fit.
    pub fn pool(&mut self, pool: &Pool) -> PoolRefV1 {
        self.overflowed.0 = self.overflowed.0.or(pool.overflowed.0);
        let range = PoolRefV1 {
            offset: PodU16::new(self.overflowed.u16(self.bytes.len(), "the pool's offset")),
            len: PodU16::new(self.overflowed.u16(pool.bytes.len(), "the pool's length")),
        };
        self.bytes.extend_from_slice(&pool.bytes);

        range
    }

    pub fn header(&mut self, kind: DocumentKind) -> DocumentHeaderV1 {
        let header = DocumentHeaderV1::new(kind, self.bytes.len());
        let fallback = DocumentHeaderV1 { kind: kind.into(), ..DocumentHeaderV1::default() };

        header.unwrap_or_else(|_| {
            self.overflowed.0 = self.overflowed.0.or(Some(Overflow("the body's length")));
            fallback
        })
    }

    /// Writes the fixed part over the zeros at the start, and returns the document, or the first
    /// field that a value did not fit.
    pub fn finish<Fixed: Pod>(mut self, fixed: &Fixed) -> Result<Vec<u8>, Overflow> {
        if let Some(overflow) = self.overflowed.0 {
            return Err(overflow);
        }

        if let Some(start) = self.bytes.get_mut(..self.fixed_len) {
            start.copy_from_slice(bytes_of(fixed));
        }

        Ok(self.bytes)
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
    fn a_count_that_does_not_fit_fails_the_document() {
        let mut writer = Writer::new::<[u8; 4]>();
        writer.table(&[0u8; 256]);

        assert_eq!(writer.finish(&[0u8; 4]), Err(Overflow("a table's count")));

        let mut addresses = AddressTable::default();
        (0..=255u8).for_each(|byte| assert_eq!(addresses.index(Address([byte; 32])), byte));
        let mut writer = Writer::new::<[u8; 4]>();
        writer.addresses(&addresses);

        assert_eq!(writer.finish(&[0u8; 4]), Err(Overflow("a table's count")));
    }
}
