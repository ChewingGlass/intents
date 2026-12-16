//! How the entries of a table are read from its bytes: a plain cast with no loop. An entry that holds
//! an enum holds it as `Checked`, which checks the field when it is read. `#[derive(Entry)]` lists
//! the fields of an entry, which the layout snapshot prints.

use bytemuck::Pod;

use super::Index;
use crate::SpecError;

pub trait Entry: Pod {
    const FIELDS: &'static [EntryField];

    fn entries(bytes: &[u8]) -> Result<&[Self], SpecError> {
        bytemuck::try_cast_slice(bytes).map_err(|_| SpecError::OutOfBounds)
    }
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
