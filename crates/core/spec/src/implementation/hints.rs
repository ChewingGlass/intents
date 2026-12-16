//! The checks of what the client-hint tables hold: applies messages, events and landed outputs,
//! flow outcomes, compute nodes, read bindings, and the kinds and sources of implementation inputs.
//! No program reads a hint, so `publish` skips these checks, and every offchain reader runs them
//! through `Implementation::parse`. A document whose hints fail them still publishes, and no
//! client can use it.

use super::view::Implementation;
use crate::SpecError;

impl Implementation<'_> {
    /// Every check of `Implementation::parse`, the client hints included. A program calls
    /// [`Self::parse_without_hints`].
    pub(super) fn validate(&self) -> Result<(), SpecError> {
        self.validate_without_hints()?;
        self.check_client_hints()
    }

    fn check_client_hints(&self) -> Result<(), SpecError> {
        let counts = self.counts()?;
        let literals = self.implementation_literals()?.len();

        self.validate_applies_messages()?;
        self.validate_landed()?;
        self.validate_read_bindings()?;
        self.validate_compute(counts)?;
        self.check_implementation_input_hints(counts)?;
        self.outcomes()?.iter().try_for_each(|outcome| self.check_outcome(outcome, literals))
    }
}
