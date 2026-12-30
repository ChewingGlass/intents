use bytemuck::{Pod, Zeroable};

use crate::wire::code::wire_code;
use crate::wire::name::{DocumentName, NameHasher};
use crate::wire::region::{Pool, Region};
use crate::wire::{Checked, PodU16, Range, Table, TableOf, Text};
use crate::{Address, Entry, LiteralV1, SpecError};

pub const MAGIC: [u8; 4] = *b"INTN";
/// The one version of the spec. A reader refuses any other, because a field that it does not know
/// can be a loosened check. A later version adds a gate only when a deployed reader must read it.
pub const SPEC_VERSION: u8 = 1;

wire_code! {
    #[derive(bytemuck::CheckedBitPattern, bytemuck::NoUninit)]
    pub enum DocumentKind {
        Interface = 1,
        Implementation = 2,
        Intent = 3,
        /// What a shielded recipe proves with (`DESIGN.md`, 4.17).
        Circuit = 4,
        /// The rules of a scope guard (`registry::guard`).
        GuardConfig = 5,
        /// The state of a scope guard for one wallet (`registry::guard`).
        GuardCounter = 6,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct DocumentHeaderV1 {
    pub magic: [u8; 4],
    pub version: u8,
    pub kind: Checked<DocumentKind, 1>,
    /// The bytes after the header.
    pub body_len: PodU16,
}

const _: () = assert!(DocumentHeaderV1::LEN == 8);

impl DocumentHeaderV1 {
    pub const LEN: usize = core::mem::size_of::<Self>();

    /// The header of a document of `kind` that is `document_len` bytes long, header included.
    pub fn new(kind: DocumentKind, document_len: usize) -> Result<Self, SpecError> {
        let body_len = document_len.checked_sub(Self::LEN).ok_or(SpecError::Truncated)?;
        let body_len = u16::try_from(body_len).map_err(|_| SpecError::TooLarge)?;

        Ok(Self { magic: MAGIC, version: SPEC_VERSION, kind: kind.into(), body_len: PodU16::new(body_len) })
    }

    /// Checks the header against the document that holds it.
    #[inline]
    pub fn check(&self, kind: DocumentKind, document_len: usize) -> Result<(), SpecError> {
        if self.magic != MAGIC {
            return Err(SpecError::BadMagic);
        }

        if self.version != SPEC_VERSION {
            return Err(SpecError::UnsupportedVersion);
        }

        if self.kind.get()? != kind {
            return Err(SpecError::WrongKind);
        }

        if Self::LEN.checked_add(usize::from(self.body_len.get())) != Some(document_len) {
            return Err(SpecError::LengthMismatch);
        }

        Ok(())
    }
}

/// The fixed part of one document kind. It starts with the header. The byte pool follows the last
/// table and ends the document.
pub trait FixedPart: Pod {
    const KIND: DocumentKind;

    /// The entry of the table that the declaration marks `held`.
    type Held: crate::wire::Entry;

    /// Where the pool starts: the end of the last table, or the end of the fixed part.
    fn pool_start(&self) -> usize;

    fn held_table(&self) -> Table<Self::Held>;
}

/// The fixed part of a kind that [`DocumentView::parse`] reads. An interface and an implementation
/// implement it only off chain, because their checks include the client hints. A program reads
/// them with `parse_without_hints`.
pub trait CheckedPart: FixedPart {
    /// The checks of the kind's tables. A kind has no default, so each kind states its own checks.
    fn validate(document: &DocumentView<'_, Self>) -> Result<(), SpecError>;
}

/// The fixed part of a document with an id and a name.
pub trait NamedPart: FixedPart {
    fn id(&self) -> &DocumentIdV1;

    fn name(&self) -> Text;
}

/// The fixed part of an interface or an implementation: a document that the registry publishes,
/// and that states postconditions with its own literals.
pub trait RecipePart: NamedPart {
    type Literals: TableOf<Self, Entry = LiteralV1>;
}

/// A document borrowed from its bytes. It finds the pool and the table marked `held` when it reads
/// the document, and any other table when an accessor is called. A kind holds one table, the one that
/// a step reads most, because the frame of a `Recipe` holds three views. Every accessor returns
/// entries in place.
#[derive(Clone, Copy)]
pub struct DocumentView<'a, T: FixedPart> {
    bytes: &'a [u8],
    fixed: &'a T,
    pool: Pool<'a>,
    held: &'a [T::Held],
}

impl<'a, T: CheckedPart> DocumentView<'a, T> {
    /// Reads the document and runs the checks of its kind.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let document = Self::read(bytes)?;
        T::validate(&document)?;

        Ok(document)
    }
}

impl<'a, T: FixedPart> DocumentView<'a, T> {
    /// Checks the header, and reads the fixed part, the pool and the held table.
    pub(crate) fn read(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let region = Region::new(bytes);
        let header: &DocumentHeaderV1 = region.fixed(0)?;
        header.check(T::KIND, bytes.len())?;
        let fixed: &'a T = region.fixed(0)?;

        Ok(Self { bytes, fixed, pool: region.pool(fixed.pool_start())?, held: region.table(fixed.held_table())? })
    }

    pub(crate) fn fixed(&self) -> &'a T {
        self.fixed
    }

    pub(crate) fn held(&self) -> &'a [T::Held] {
        self.held
    }

    /// The length of the whole document, header included.
    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Bytes of the pool, such as a name, a template, or a literal.
    #[inline]
    pub fn text(&self, text: Text) -> Result<&'a [u8], SpecError> {
        self.pool.text(text)
    }

    #[inline]
    pub fn pool(&self) -> Result<Pool<'a>, SpecError> {
        Ok(self.pool)
    }

    #[inline]
    pub(crate) fn table<U: crate::wire::Entry>(&self, table: Table<U>) -> Result<&'a [U], SpecError> {
        Region::new(self.bytes).table(table)
    }

    /// The entries of `range` in the table that its marker names.
    #[inline]
    pub fn resolve<M: TableOf<T>>(&self, range: Range<M>) -> Result<&'a [M::Entry], SpecError> {
        let entries = M::entries(self)?;

        entries.get(range.within(entries.len())?).ok_or(SpecError::OutOfBounds)
    }

    /// The entry at `index` in the table that its marker names.
    #[inline]
    pub fn entry<M: TableOf<T>>(&self, index: crate::Index<M>) -> Result<&'a M::Entry, SpecError> {
        M::entries(self)?.get(usize::from(index)).ok_or(SpecError::BadIndex)
    }
}

impl<'a, T: NamedPart> DocumentView<'a, T> {
    pub fn id(&self) -> &'a DocumentIdV1 {
        self.fixed.id()
    }

    /// The name's bytes. Text that names the document uses [`Self::bound_name`].
    pub fn name(&self) -> Result<&'a [u8], SpecError> {
        self.text(self.fixed.name())
    }

    /// The name, checked against the id's name hash.
    pub fn bound_name<H: NameHasher>(&self) -> Result<DocumentName<'a>, SpecError> {
        DocumentName::bind::<H>(self.name()?, self.id())
    }
}

/// The fixed part of an account that one program writes, and only after its checks pass, such as
/// a guard's config. A reader of the account skips the checks.
pub trait StoredPart: FixedPart {}

impl<'a, T: StoredPart> DocumentView<'a, T> {
    /// Reads the header and the fixed part, and skips the checks of the kind. An accessor still
    /// fails on an index out of bounds.
    #[inline]
    pub fn parse_stored(bytes: &'a [u8]) -> Result<Self, SpecError> {
        Self::read(bytes)
    }

    /// The fixed part, whose fields its program reads directly.
    #[inline]
    pub fn fixed_part(&self) -> &'a T {
        self.fixed
    }
}

/// A stored document that its program changes in place. The tables keep their counts, so a change
/// moves no byte. The accessors that `#[document]` generates on it split the bytes into the fixed
/// part and each table.
pub struct DocumentMut<'a, T: StoredPart> {
    bytes: &'a mut [u8],
    fixed: core::marker::PhantomData<T>,
}

impl<'a, T: StoredPart> DocumentMut<'a, T> {
    /// Checks the header as [`DocumentView::parse_stored`] does.
    #[inline]
    pub fn read(bytes: &'a mut [u8]) -> Result<Self, SpecError> {
        DocumentView::<T>::read(bytes)?;

        Ok(Self { bytes, fixed: core::marker::PhantomData })
    }

    /// The fixed part and the bytes after it.
    #[inline]
    pub fn split(&mut self) -> Result<(&mut T, &mut [u8]), SpecError> {
        let (fixed, rest) = self.bytes.split_at_mut_checked(core::mem::size_of::<T>()).ok_or(SpecError::Truncated)?;
        let fixed = bytemuck::try_from_bytes_mut(fixed).map_err(|_| SpecError::Truncated)?;

        Ok((fixed, rest))
    }
}

/// The entries of one table, the bytes after them, and where those bytes start in the document.
pub struct SplitTable<'r, U> {
    pub entries: &'r mut [U],
    pub rest: &'r mut [u8],
    pub next: usize,
}

/// The entries of `table` at the start of `rest`, which starts at `at` in the document. A table that
/// does not start at `at` is not in the canonical layout.
#[inline]
pub fn split_table<U: Pod>(rest: &mut [u8], at: usize, table: crate::Table<U>) -> Result<SplitTable<'_, U>, SpecError> {
    if usize::from(table.offset()) != at {
        return Err(SpecError::NotCanonical);
    }

    let len = core::mem::size_of::<U>().checked_mul(usize::from(table.count())).ok_or(SpecError::OutOfBounds)?;
    let (entries, rest) = rest.split_at_mut_checked(len).ok_or(SpecError::OutOfBounds)?;
    let entries = bytemuck::try_cast_slice_mut(entries).map_err(|_| SpecError::OutOfBounds)?;
    let next = at.checked_add(len).ok_or(SpecError::OutOfBounds)?;

    Ok(SplitTable { entries, rest, next })
}

impl<'a, T: RecipePart> DocumentView<'a, T> {
    /// Reads the header and the fixed part, and skips the checks of [`Self::parse`]. Only for a
    /// document that the registry published: `publish` writes a version account once, after
    /// `parse` passes, and the account never changes. An accessor still fails on an index out
    /// of bounds.
    pub fn parse_published(bytes: &'a [u8]) -> Result<Self, SpecError> {
        Self::read(bytes)
    }

    /// The bytes of literal `index`.
    #[inline]
    pub fn literal(&self, index: crate::Index<T::Literals>) -> Result<&'a [u8], SpecError> {
        self.text(self.entry(index)?.bytes)
    }

    /// Literal `index` as an amount, such as a postcondition's bound.
    #[inline]
    pub fn literal_amount(&self, index: crate::Index<T::Literals>) -> Result<u128, SpecError> {
        let literal = self.entry(index)?;

        crate::values::literal::literal_amount(literal, self.text(literal.bytes)?)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable, Entry)]
pub struct SemverV1 {
    pub major: PodU16,
    pub minor: PodU16,
    pub patch: PodU16,
}

/// `1.2.3`, as JSON and a signed message write a version.
impl core::fmt::Display for SemverV1 {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}.{}.{}", self.major.get(), self.minor.get(), self.patch.get())
    }
}

/// Orders by the numbers. A derived order would compare the little-endian bytes.
impl Ord for SemverV1 {
    #[inline]
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        let parts = |version: &Self| (version.major.get(), version.minor.get(), version.patch.get());

        parts(self).cmp(&parts(other))
    }
}

impl PartialOrd for SemverV1 {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl SemverV1 {
    /// Whether the caret range `^self` accepts `version`: the same major version, and no lower.
    pub fn caret_accepts(self, version: Self) -> bool {
        version.major == self.major && version >= self
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable, Entry)]
pub struct DocumentIdV1 {
    pub publisher: Address,
    /// SHA-256 of the name, such as `token.transfer`.
    pub name_hash: [u8; 32],
    pub version: SemverV1,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::describe;
    use crate::{CircuitDoc, ImplementationDoc, IntentDoc, InterfaceDoc};

    #[test]
    fn layout_is_pinned() {
        assert_eq!(DocumentHeaderV1::LEN, 8);
        assert_eq!(core::mem::size_of::<DocumentIdV1>(), 70);
        assert_eq!(SPEC_VERSION, 1);
        assert_eq!(&MAGIC, b"INTN");
    }

    /// The registry reads a published document without its layout checks, so a stored document must
    /// keep the layout of its version. A layout change needs a decision on `SPEC_VERSION`: bump it, or
    /// deploy to fresh registry state. Then update this pin.
    #[test]
    fn the_document_layouts_are_pinned_with_the_spec_version() {
        use sha2::{Digest, Sha256};

        let layouts = [CircuitDoc::LAYOUT, ImplementationDoc::LAYOUT, IntentDoc::LAYOUT, InterfaceDoc::LAYOUT];
        let digest = layouts.iter().fold(Sha256::new(), |hasher, layout| hasher.chain_update(describe(layout)));
        let hex: alloc::string::String = digest.finalize().iter().map(|byte| alloc::format!("{byte:02x}")).collect();

        assert_eq!(
            (SPEC_VERSION, hex.as_str()),
            (1, "bcd600ebf5c40b3dc8808a7347a82e6a3ea8ad2b82a19a7ee36435300c358828")
        );
    }

    #[test]
    fn header_accepts_its_own_document() {
        let header = DocumentHeaderV1::new(DocumentKind::Implementation, 108).unwrap();

        assert_eq!(header.check(DocumentKind::Implementation, 108), Ok(()));
    }

    #[test]
    fn header_refuses_another_version() {
        let header = DocumentHeaderV1::new(DocumentKind::Implementation, 8).unwrap();

        for version in [0, SPEC_VERSION + 1, u8::MAX] {
            let other = DocumentHeaderV1 { version, ..header };

            assert_eq!(other.check(DocumentKind::Implementation, 8), Err(SpecError::UnsupportedVersion));
        }
    }

    #[test]
    fn header_refuses_another_kind_and_another_length() {
        let header = DocumentHeaderV1::new(DocumentKind::Interface, 8).unwrap();

        assert_eq!(header.check(DocumentKind::Implementation, 8), Err(SpecError::WrongKind));
        assert_eq!(header.check(DocumentKind::Interface, 9), Err(SpecError::LengthMismatch));
    }
}
