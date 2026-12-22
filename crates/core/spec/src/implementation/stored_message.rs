//! Where an implementation's instructions hold the stored message of the stated intent
//! (`DESIGN.md`, 4.7). The registry checks that the message holds only the nested call.

use bytemuck::{Pod, Zeroable};

use super::declarations::{check_len, check_program, MAX_MATCH_BYTES};
use super::view::Implementation;
use crate::values::counts::Counts;
use crate::wire::Checked;
use crate::{SpecError, Text, ValueRef};

/// `program` is none when the implementation stores no message.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct StoredMessageV1 {
    pub program: Checked<ValueRef, 2>,
    pub data_prefix: Text,
    pub offset: u8,
}

const _: () = assert!(core::mem::size_of::<StoredMessageV1>() == 7);
const _: () = assert!(core::mem::offset_of!(StoredMessageV1, data_prefix) == 2);
const _: () = assert!(core::mem::offset_of!(StoredMessageV1, offset) == 6);
const _: () = assert!(core::mem::align_of::<StoredMessageV1>() == 1);

/// Each instruction of `program` whose data starts with `data_prefix` holds a message. Its `u32`
/// length is at `offset` in the data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredMessage<'a> {
    pub program: ValueRef,
    pub data_prefix: &'a [u8],
    pub offset: usize,
}

impl<'a> Implementation<'a> {
    /// The stored message, or `None` when the implementation declares none.
    pub fn stored_message(&self) -> Result<Option<StoredMessage<'a>>, SpecError> {
        let doc = &self.fixed().stored_message;
        let program = doc.program.get()?;

        if program.is_none() {
            return match *doc == StoredMessageV1::default() {
                true => Ok(None),
                false => Err(SpecError::BadCode),
            };
        }

        Ok(Some(StoredMessage { program, data_prefix: self.text(doc.data_prefix)?, offset: usize::from(doc.offset) }))
    }

    /// An empty prefix would match every instruction of the program, so the prefix is not empty.
    pub(super) fn validate_stored_message(&self, counts: Counts) -> Result<(), SpecError> {
        let Some(message) = self.stored_message()? else { return Ok(()) };
        check_program(counts, self.fixed().stored_message.program)?;
        check_len(message.data_prefix, MAX_MATCH_BYTES)?;

        match !message.data_prefix.is_empty() && self.stated_payer()?.is_some() {
            true => Ok(()),
            false => Err(SpecError::BadRecipe),
        }
    }
}
