//! Every check of the registry's `publish` that a document's own bytes and its implemented interface
//! decide. The instruction and the registry's text builder both call these, so a check that the spec
//! adds runs in both. `publish` also checks an interface against the versions beside it in its major
//! with `check_minor_successor`, because those are other accounts.
//!
//! The compiler keeps its own order of these checks. It compiles against the newest interface version
//! of a range, and `publish` checks against the lowest, so it cannot call [`Implementation::publishable`].

use crate::limits::{check_implementation, Exceeded, LimitError};
use crate::template::unambiguous::{self, Ambiguity};
use crate::values::message_coverage::unprinted_inputs;
use crate::wire::Inputs;
use crate::{Fits, Implementation, Index, Interface, SpecError};

/// Why `publish` refuses a document. Each variant keeps its cause, so that the compiler can report it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishError {
    Spec(SpecError),
    Limit(Exceeded),
    /// The message does not print this interface input, and the input can change the transaction.
    Unprinted(Index<Inputs>),
    Ambiguity(Ambiguity),
}

impl From<SpecError> for PublishError {
    fn from(error: SpecError) -> Self {
        Self::Spec(error)
    }
}

impl From<LimitError> for PublishError {
    fn from(error: LimitError) -> Self {
        match error {
            LimitError::Spec(error) => Self::Spec(error),
            LimitError::Exceeded(exceeded) => Self::Limit(exceeded),
        }
    }
}

impl From<Ambiguity> for PublishError {
    fn from(ambiguity: Ambiguity) -> Self {
        Self::Ambiguity(ambiguity)
    }
}

impl<'a> Interface<'a> {
    /// Reads an interface with the checks of `publish` and the limits of `DESIGN.md` 4.9.
    pub fn publishable(bytes: &'a [u8]) -> Result<Self, PublishError> {
        let interface = Self::parse_without_hints(bytes)?;
        interface.check_limits()?;

        Ok(interface)
    }
}

impl<'a> Implementation<'a> {
    /// Reads an implementation with every check of `publish` against `implements`, the interface
    /// version that it names. The returned witness is the one constructor of [`Fits`].
    pub fn publishable(bytes: &'a [u8], implements: Interface<'_>) -> Result<Fits<'a>, PublishError> {
        let fits = Self::parse_for(bytes, &implements)?;
        let implementation = fits.implementation();
        check_implementation(&implementation)?;

        let message = implementation.message()?;
        let mut unprinted = unprinted_inputs(&implements, message, implementation.applies_checks()?)?;

        if let Some(input) = unprinted.next() {
            return Err(PublishError::Unprinted(Index::new(input)));
        }

        unambiguous::check_message(implements, implementation)?;

        Ok(fits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Fixture, InterfaceFixture};

    /// The system transfer with `message`, against `token.transfer`.
    fn publishable(message: &[u8]) -> Result<(), PublishError> {
        let interface = InterfaceFixture::token_transfer().build();
        let interface = Interface::publishable(&interface)?;
        let mut fixture = Fixture::system_transfer();
        fixture.message = fixture.text(message);

        Implementation::publishable(&fixture.build(), interface).map(|_| ())
    }

    #[test]
    fn publishes_a_message_that_prints_each_input() {
        assert_eq!(publishable(b"transfer {i3} {i2} from {i0} to {i1} with memo {i4}"), Ok(()));
    }

    #[test]
    fn refuses_a_message_that_leaves_out_an_input() {
        let refused = publishable(b"transfer {i3} {i2} from {i0} with memo {i4}");

        assert_eq!(refused, Err(PublishError::Unprinted(Index::new(1))));
    }

    #[test]
    fn refuses_an_ambiguous_message() {
        let refused = publishable(b"transfer {i3} {i2} from {i0}{i1} with memo {i4}");

        assert_eq!(refused, Err(PublishError::Ambiguity(Ambiguity::ValuesTouch)));
    }
}
