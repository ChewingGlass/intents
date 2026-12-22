use bytemuck::{Pod, Zeroable};

use crate::wire::code::wire_code;
use crate::wire::name::{DocumentName, NameHasher};
use crate::wire::region::{bounded_slice, Pool, Region};
use crate::wire::{Checked, PodU16, Range, Table, TableOf, Text};
use crate::{Address, LiteralV1, SpecError};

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
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct DocumentHeaderV1 {
    pub magic: [u8; 4],
    pub version: u8,
    pub kind: Checked<DocumentKind, 1>,
    /// The bytes after the header.
    pub body_len: PodU16,
}

const _: () = assert!(DocumentHeaderV1::LEN == 8);
const _: () = assert!(core::mem::align_of::<DocumentHeaderV1>() == 1);
const _: () = assert!(core::mem::offset_of!(DocumentHeaderV1, version) == 4);
const _: () = assert!(core::mem::offset_of!(DocumentHeaderV1, kind) == 5);
const _: () = assert!(core::mem::offset_of!(DocumentHeaderV1, body_len) == 6);

impl DocumentHeaderV1 {
    pub const LEN: usize = core::mem::size_of::<Self>();

    /// The header of a document of `kind` that is `document_len` bytes long, header included.
    pub fn new(kind: DocumentKind, document_len: usize) -> Result<Self, SpecError> {
        let body_len = document_len.checked_sub(Self::LEN).ok_or(SpecError::Truncated)?;
        let body_len = u16::try_from(body_len).map_err(|_| SpecError::TooLarge)?;

        Ok(Self { magic: MAGIC, version: SPEC_VERSION, kind: kind.into(), body_len: PodU16::new(body_len) })
    }

    /// Checks the header against the document that holds it.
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

    /// Where the pool starts: the end of the last table, or the end of the fixed part.
    fn pool_start(&self) -> usize;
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

/// A document view whose pool holds the bytes that its tables name.
#[cfg(not(target_os = "solana"))]
pub(crate) trait Texts<'a> {
    fn text(&self, text: Text) -> Result<&'a [u8], SpecError>;
}

/// A document borrowed from its bytes. It keeps the whole document and its fixed part, so that it
/// stays small enough for a program's stack frame, and finds the body from the header. Each
/// accessor finds its table from the fixed part, and returns entries in place.
#[derive(Clone, Copy)]
pub struct DocumentView<'a, T> {
    bytes: &'a [u8],
    fixed: &'a T,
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
    /// Checks the header and reads the fixed part.
    pub(crate) fn read(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let header: &DocumentHeaderV1 = Region::new(bytes).fixed(0)?;
        header.check(T::KIND, bytes.len())?;

        Ok(Self { bytes, fixed: Region::new(bytes).fixed(0)? })
    }

    pub(crate) fn fixed(&self) -> &'a T {
        self.fixed
    }

    /// The length of the whole document, header included.
    pub(crate) fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Bytes of the pool, such as a name, a template, or a literal. The pool fills the document
    /// from `pool_start`, so the text is the bytes at its offset from there.
    #[inline]
    pub fn text(&self, text: Text) -> Result<&'a [u8], SpecError> {
        let offset = self.fixed.pool_start().checked_add(usize::from(text.offset())).ok_or(SpecError::OutOfBounds)?;

        bounded_slice(self.bytes, offset, usize::from(text.len()))
    }

    #[inline]
    pub fn pool(&self) -> Result<Pool<'a>, SpecError> {
        Region::new(self.bytes).pool(self.fixed.pool_start())
    }

    #[inline]
    pub(crate) fn table<U: crate::wire::Entry>(&self, table: Table<U>) -> Result<&'a [U], SpecError> {
        Region::new(self.bytes).table(table)
    }

    /// The entries of `range` in the table that its marker names.
    #[inline]
    pub fn resolve<M: TableOf<T>>(&self, range: Range<M>) -> Result<&'a [M::Entry], SpecError> {
        let entries = self.table(M::table(self.fixed))?;

        entries.get(range.within(entries.len())?).ok_or(SpecError::OutOfBounds)
    }

    /// The entry at `index` in the table that its marker names.
    #[inline]
    pub fn entry<M: TableOf<T>>(&self, index: crate::Index<M>) -> Result<&'a M::Entry, SpecError> {
        self.table(M::table(self.fixed))?.get(usize::from(index)).ok_or(SpecError::BadIndex)
    }
}

#[cfg(not(target_os = "solana"))]
impl<'a, T: FixedPart> Texts<'a> for DocumentView<'a, T> {
    fn text(&self, text: Text) -> Result<&'a [u8], SpecError> {
        DocumentView::text(self, text)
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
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
            (1, "fafc2374abc8a0101097165d62a480a3487373779331e1d31111d4fd48af1974")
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
