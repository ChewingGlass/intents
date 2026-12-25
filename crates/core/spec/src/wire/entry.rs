//! How the entries of a table are read from its bytes: a plain cast with no loop. An entry that holds
//! an enum holds it as `Checked`, which checks the field when it is read. `#[derive(Entry)]` lists
//! the fields of an entry, which the layout snapshot prints.
//!
//! `core::str::from_utf8` reads 16 bytes in one step only from an address that is a multiple of 8.
//! Before that address, it reads each byte in a step of about 15 instructions. Account data starts
//! at a multiple of 8, so a stored text that a program validates starts at a data offset that is a
//! multiple of [`TEXT_ALIGN`]. A 17-byte scope rule 4 bytes past such an offset cost 143 CU more for
//! each read. `#[text]` on a field of an entry asserts it inside the entry, and [`text_offset`]
//! asserts it for the start of a table or of an account field.

use bytemuck::Pod;

use super::Index;
use crate::SpecError;

pub trait Entry: Pod {
    const FIELDS: &'static [EntryField];

    fn entries(bytes: &[u8]) -> Result<&[Self], SpecError> {
        bytemuck::try_cast_slice(bytes).map_err(|_| SpecError::OutOfBounds)
    }
}

pub const TEXT_ALIGN: usize = 8;

/// `offset`, the data offset of a stored text or of a table whose entries hold one. A `const` that
/// calls it does not compile when `offset` is not a multiple of [`TEXT_ALIGN`].
pub const fn text_offset(offset: usize) -> usize {
    assert!(offset.is_multiple_of(TEXT_ALIGN), "a stored text starts at a multiple of 8 bytes");

    offset
}

/// One field of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryField {
    pub name: &'static str,
    pub offset: usize,
    pub size: usize,
    pub ty: &'static str,
}

/// A one-byte entry that names an entry of the table that marker `M` names.
impl<M: Pod> Entry for Index<M> {
    const FIELDS: &'static [EntryField] = &[EntryField { name: "0", offset: 0, size: 1, ty: "Index" }];
}

/// A one-byte entry that is its own value.
impl Entry for u8 {
    const FIELDS: &'static [EntryField] = &[EntryField { name: "0", offset: 0, size: 1, ty: "u8" }];
}
