//! The checks of what the client-hint tables hold: applies messages, compute nodes, read
//! bindings, the kinds and sources of implementation inputs, and the restrictions. No program reads a hint, so
//! `publish` skips these checks, and every offchain reader runs them through
//! `Implementation::parse`. A document whose hints fail them still publishes, and no client can use
//! it.

use super::fits::Implemented;
use super::view::Implementation;
use crate::SpecError;

impl Implementation<'_> {
    /// Every check of `Implementation::parse`, the client hints included, without the interface.
    /// A program calls [`Self::publishable`].
    pub(super) fn validate(&self) -> Result<(), SpecError> {
        self.validate_without_hints(Implemented::UNREAD)?;
        self.check_client_hints()
    }

    fn check_client_hints(&self) -> Result<(), SpecError> {
        let counts = self.counts(Implemented::UNREAD)?;

        self.validate_applies_messages()?;
        self.validate_read_bindings()?;
        self.validate_compute(counts)?;
        self.validate_restrictions()?;
        self.check_implementation_input_hints(counts)
    }
}
