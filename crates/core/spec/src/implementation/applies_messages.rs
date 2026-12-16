//! The text that a client shows when an `applies` check fails, such as `the stake program
//! delegates at least 1 SOL`. The table holds no entry, or one entry for each `applies` check, and
//! an empty entry means that the check has no message.
//!
//! Nobody signs a message, and no check reads it.

#[cfg(not(target_os = "solana"))]
use super::view::Implementation;
use crate::PoolRefV1;
#[cfg(not(target_os = "solana"))]
use crate::SpecError;

const _: () = assert!(core::mem::size_of::<PoolRefV1>() == 4);

#[cfg(not(target_os = "solana"))]
impl<'a> Implementation<'a> {
    fn applies_messages(&self) -> Result<&'a [PoolRefV1], SpecError> {
        self.table(self.fixed().applies_messages)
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
