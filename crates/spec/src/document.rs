use bytemuck::{Pod, Zeroable};

use crate::code::wire_code;
use crate::region::Region;
use crate::{Address, PodU16, PoolRefV1, SpecError, TableRefV1};

pub const MAGIC: [u8; 4] = *b"SDPI";
/// The one version of the spec. A reader refuses any other, because a field that it does not know
/// can be a loosened check. A later version adds a gate only when a deployed reader must read it.
pub const SPEC_VERSION: u8 = 2;

wire_code! {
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
    pub kind: u8,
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

        if DocumentKind::try_from(self.kind)? != kind {
            return Err(SpecError::WrongKind);
        }

        if Self::LEN.checked_add(usize::from(self.body_len.get())) != Some(document_len) {
            return Err(SpecError::LengthMismatch);
        }

        Ok(())
    }
}

/// The fixed part of one document kind. It starts with the header and names the byte pool.
pub(crate) trait FixedPart: Pod {
    const KIND: DocumentKind;

    fn pool(&self) -> PoolRefV1;
}

/// A document view whose pool holds the bytes that its tables name.
#[cfg(not(target_os = "solana"))]
pub(crate) trait Texts<'a> {
    fn text(&self, range: PoolRefV1) -> Result<&'a [u8], SpecError>;
}

/// A document borrowed from its bytes. It keeps the whole document and its fixed part, so that it
/// stays small enough for a program's stack frame, and finds the body from the header.
#[derive(Clone, Copy)]
pub(crate) struct DocumentView<'a, T> {
    bytes: &'a [u8],
    fixed: &'a T,
}

impl<'a, T: FixedPart> DocumentView<'a, T> {
    /// Checks the header and reads the fixed part. Each kind checks its own tables.
    pub(crate) fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let header: &DocumentHeaderV1 = Region::new(bytes).fixed(0)?;
        header.check(T::KIND, bytes.len())?;

        Ok(Self { bytes, fixed: Region::new(bytes).fixed(0)? })
    }

    pub(crate) fn fixed(&self) -> &'a T {
        self.fixed
    }

    /// Bytes of the pool, such as a name, a template, or a literal.
    pub(crate) fn text(&self, range: PoolRefV1) -> Result<&'a [u8], SpecError> {
        Region::new(self.bytes).pool(self.fixed.pool())?.get(range)
    }

    pub(crate) fn table<U: Pod>(&self, table: TableRefV1) -> Result<&'a [U], SpecError> {
        Region::new(self.bytes).table(table)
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

    #[test]
    fn layout_is_pinned() {
        assert_eq!(DocumentHeaderV1::LEN, 8);
        assert_eq!(core::mem::size_of::<DocumentIdV1>(), 70);
        assert_eq!(SPEC_VERSION, 2);
    }

    #[test]
    fn header_accepts_its_own_document() {
        let header = DocumentHeaderV1::new(DocumentKind::Implementation, 108).unwrap();

        assert_eq!(header.check(DocumentKind::Implementation, 108), Ok(()));
    }

    #[test]
    fn header_refuses_another_version() {
        let header = DocumentHeaderV1::new(DocumentKind::Implementation, 8).unwrap();

        for version in [0, 1, SPEC_VERSION + 1] {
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
