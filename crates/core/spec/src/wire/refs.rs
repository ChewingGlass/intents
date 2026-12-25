//! `Table<T>`, `Range<M>`, `Index<M>` and `Text`. A table names its entry type, and a range or an
//! index names the table that it points into by a marker type, so a reader cannot read another
//! table through it. Two tables can hold the same entry type, such as the seeds and the segments.

use crate::Entry;
use core::marker::PhantomData;

use bytemuck::{Pod, Zeroable};

use crate::wire::document::{DocumentView, FixedPart};
use crate::wire::PodU16;
use crate::SpecError;

/// The bytes of a `Text`: a range of the document's pool.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct TextRefV1 {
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

/// The table that marker `Self` names in documents of kind `Fixed`. A marker can name a table in
/// several kinds, such as the addresses of an interface and of an implementation.
pub trait TableOf<Fixed: FixedPart> {
    type Entry: super::Entry;

    fn entries<'a>(view: &DocumentView<'a, Fixed>) -> Result<&'a [Self::Entry], SpecError>;
}

/// A table of `count` entries of `T`, from the start of the document. `T` can be an entry that only
/// some bit patterns are, so `Table` is Pod by the audited impl in `table_pod.rs`, not by a derive.
#[repr(transparent)]
#[derive(Zeroable)]
#[zeroable(bound = "")]
pub struct Table<T> {
    pub(super) raw: TableRefV1,
    pub(super) entry: PhantomData<T>,
}

/// A run of entries of the table that marker `M` names.
#[repr(transparent)]
#[derive(Pod, Zeroable)]
pub struct Range<M> {
    raw: RangeV1,
    table: PhantomData<M>,
}

/// One entry of the table that marker `M` names.
#[repr(transparent)]
#[derive(Pod, Zeroable)]
pub struct Index<M> {
    raw: u8,
    table: PhantomData<M>,
}

/// Bytes of the document's pool, such as a name, a template or a literal.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable, Entry)]
pub struct Text {
    raw: TextRefV1,
}

/// `N` bytes that the parser requires to be zero, so that a later version can give them a meaning.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Pod, Zeroable)]
pub struct Reserved<const N: usize>([u8; N]);

impl<const N: usize> Reserved<N> {
    pub const ZERO: Self = Self([0; N]);

    pub fn is_zero(&self) -> bool {
        self.0.iter().all(|byte| *byte == 0)
    }
}

impl<const N: usize> Default for Reserved<N> {
    fn default() -> Self {
        Self::ZERO
    }
}

const _: () = assert!(core::mem::size_of::<Table<u8>>() == 3);
const _: () = assert!(core::mem::size_of::<Range<u8>>() == 2);
const _: () = assert!(core::mem::size_of::<Index<u8>>() == 1);
const _: () = assert!(core::mem::size_of::<Text>() == 4);
const _: () = assert!(core::mem::align_of::<Table<u8>>() == 1);
const _: () = assert!(core::mem::align_of::<Range<u8>>() == 1);
const _: () = assert!(core::mem::align_of::<Text>() == 1);

/// `Clone`, `Copy`, `PartialEq`, `Eq`, `Hash`, `Default` and `Debug` without a bound on the type
/// parameter, which a derive would add.
macro_rules! phantom_traits {
    ($name:ident) => {
        impl<T> Clone for $name<T> {
            fn clone(&self) -> Self {
                *self
            }
        }

        impl<T> Copy for $name<T> {}

        impl<T> PartialEq for $name<T> {
            fn eq(&self, other: &Self) -> bool {
                self.raw == other.raw
            }
        }

        impl<T> Eq for $name<T> {}

        impl<T> core::hash::Hash for $name<T> {
            fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
                self.raw.hash(state)
            }
        }

        impl<T> Default for $name<T> {
            fn default() -> Self {
                Self::EMPTY
            }
        }

        impl<T> core::fmt::Debug for $name<T> {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                core::fmt::Debug::fmt(&self.raw, f)
            }
        }
    };
}

phantom_traits!(Table);
phantom_traits!(Range);
phantom_traits!(Index);

/// The accessors take `&self`. A read by value loads all the bytes, and the program then compares
/// them as one wide integer, which costs size and compute.
impl<T> Table<T> {
    const EMPTY: Self = Self::new(0, 0);

    pub const fn new(offset: u16, count: u8) -> Self {
        Self { raw: TableRefV1 { offset: PodU16::new(offset), count }, entry: PhantomData }
    }

    #[inline]
    pub fn offset(&self) -> u16 {
        self.raw.offset.get()
    }

    #[inline]
    pub fn count(&self) -> u8 {
        self.raw.count
    }

    /// Where the table's entries end.
    #[inline]
    pub fn end(&self) -> usize {
        let len = usize::from(self.count()).saturating_mul(core::mem::size_of::<T>());

        usize::from(self.offset()).saturating_add(len)
    }
}

impl<M> Range<M> {
    const EMPTY: Self = Self::new(0, 0);

    pub const fn new(first: u8, count: u8) -> Self {
        Self { raw: RangeV1 { first, count }, table: PhantomData }
    }

    /// The entries `first..end` of a table, when both fit a `u8`.
    #[cfg(not(target_os = "solana"))]
    pub fn try_new(first: usize, end: usize) -> Result<Self, SpecError> {
        let count = end.checked_sub(first).ok_or(SpecError::OutOfBounds)?;
        let narrow = |value: usize| u8::try_from(value).map_err(|_| SpecError::OutOfBounds);

        Ok(Self::new(narrow(first)?, narrow(count)?))
    }

    #[inline]
    pub fn first(&self) -> u8 {
        self.raw.first
    }

    #[inline]
    pub fn count(&self) -> u8 {
        self.raw.count
    }

    /// The range as indexes of a table with `len` entries.
    pub(crate) fn within(self, len: usize) -> Result<core::ops::Range<usize>, SpecError> {
        let start = usize::from(self.raw.first);
        let end = start.checked_add(usize::from(self.raw.count)).ok_or(SpecError::OutOfBounds)?;

        if end > len {
            return Err(SpecError::OutOfBounds);
        }

        Ok(start..end)
    }
}

impl<M> Index<M> {
    const EMPTY: Self = Self::new(0);

    pub const fn new(index: u8) -> Self {
        Self { raw: index, table: PhantomData }
    }
}

impl<M> PartialOrd for Index<M> {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<M> Ord for Index<M> {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.raw.cmp(&other.raw)
    }
}

impl<M> From<Index<M>> for u8 {
    fn from(index: Index<M>) -> Self {
        index.raw
    }
}

impl<M> From<Index<M>> for usize {
    fn from(index: Index<M>) -> Self {
        usize::from(index.raw)
    }
}

/// An intent holds the interface's inputs first, so an input of the interface is at its own index.
impl From<Index<super::Inputs>> for Index<super::IntentInputs> {
    fn from(input: Index<super::Inputs>) -> Self {
        Self::new(input.raw)
    }
}

impl<M> core::fmt::Display for Index<M> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.raw.fmt(f)
    }
}

impl Text {
    pub const fn new(offset: u16, len: u16) -> Self {
        Self { raw: TextRefV1 { offset: PodU16::new(offset), len: PodU16::new(len) } }
    }

    /// The offset from the start of the pool.
    #[inline]
    pub fn offset(&self) -> u16 {
        self.raw.offset.get()
    }

    #[inline]
    pub fn len(&self) -> u16 {
        self.raw.len.get()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The little-endian offset, then the little-endian length, as a payload holds them.
    pub fn to_bytes(self) -> [u8; 4] {
        let TextRefV1 { offset: PodU16([a, b]), len: PodU16([c, d]) } = self.raw;

        [a, b, c, d]
    }

    pub fn from_bytes([a, b, c, d]: [u8; 4]) -> Self {
        Self { raw: TextRefV1 { offset: PodU16([a, b]), len: PodU16([c, d]) } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_fits_its_two_bytes_or_fails() {
        assert_eq!(Range::<u8>::try_new(3, 5), Ok(Range::new(3, 2)));
        assert_eq!(Range::<u8>::try_new(255, 256), Ok(Range::new(255, 1)));
        assert_eq!(Range::<u8>::try_new(256, 257), Err(SpecError::OutOfBounds));
        assert_eq!(Range::<u8>::try_new(0, 256), Err(SpecError::OutOfBounds));
        assert_eq!(Range::<u8>::try_new(5, 3), Err(SpecError::OutOfBounds));
    }

    #[test]
    fn range_stays_inside_its_table() {
        assert_eq!(Range::<u8>::new(1, 2).within(3), Ok(1..3));
        assert_eq!(Range::<u8>::new(2, 2).within(3), Err(SpecError::OutOfBounds));
    }

    #[test]
    fn text_round_trips_its_payload_bytes() {
        let text = Text::new(300, 6);

        assert_eq!(text.to_bytes(), [44, 1, 6, 0]);
        assert_eq!(Text::from_bytes(text.to_bytes()), text);
    }
}
