//! The text that a client shows when an `applies` check fails, such as `the stake program
//! delegates at least 1 SOL`. Spec 1.8 adds them. Their fixed part follows the read bindings' fixed
//! part in the extension area. The table holds no entry, or one entry for each `applies` check, and
//! an empty entry means that the check has no message.
//!
//! Nobody signs a message, and no check reads it.

use bytemuck::{Pod, Zeroable};

use super::build::BuildDocV1;
use super::compute::ComputeDocV1;
use super::landed::LandedDocV1;
use super::names::NamesDocV1;
use super::read_bindings::ReadBindingsDocV1;
use super::view::Implementation;
use crate::region::Region;
use crate::{PoolRefV1, SpecError, TableRefV1, GUARANTEES_MINOR};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AppliesMessagesDocV1 {
    pub messages: TableRefV1,
}

const _: () = assert!(core::mem::size_of::<AppliesMessagesDocV1>() == 3);
const _: () = assert!(core::mem::size_of::<PoolRefV1>() == 4);

impl<'a> Implementation<'a> {
    /// The messages' fixed part, or none before spec 1.8.
    pub fn applies_messages_doc(&self) -> Result<Option<&'a AppliesMessagesDocV1>, SpecError> {
        if self.spec_minor() < GUARANTEES_MINOR {
            return Ok(None);
        }

        let offset = self
            .recipe_extension_len()?
            .saturating_add(core::mem::size_of::<NamesDocV1>())
            .saturating_add(core::mem::size_of::<LandedDocV1>())
            .saturating_add(core::mem::size_of::<BuildDocV1>())
            .saturating_add(core::mem::size_of::<ComputeDocV1>())
            .saturating_add(core::mem::size_of::<ReadBindingsDocV1>());

        Region::new(self.extension()).fixed(offset).map(Some)
    }

    fn applies_messages(&self) -> Result<&'a [PoolRefV1], SpecError> {
        match self.applies_messages_doc()? {
            Some(doc) => self.table(doc.messages),
            None => Ok(&[]),
        }
    }

    /// The message of `applies` check `index`, or none when it states none.
    pub fn applies_message(&self, index: u8) -> Result<Option<&'a [u8]>, SpecError> {
        match self.applies_messages()?.get(usize::from(index)) {
            Some(message) if message.len.get() > 0 => self.text(*message).map(Some),
            Some(_) | None => Ok(None),
        }
    }

    /// The table is empty or has one entry for each check, and each message is text that a signer
    /// could read.
    pub(super) fn validate_applies_messages(&self) -> Result<(), SpecError> {
        let messages = self.applies_messages()?;

        if !messages.is_empty() && messages.len() != self.applies()?.len() {
            return Err(SpecError::BadIndex);
        }

        messages.iter().try_for_each(|message| match crate::text::signable_literal(self.text(*message)?) {
            true => Ok(()),
            false => Err(SpecError::BadText),
        })
    }
}
