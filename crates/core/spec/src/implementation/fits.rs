//! An implementation that `publish` checked against the interface version that it implements.

use super::view::Implementation;
use crate::{Interface, SpecError};

/// The interface tables that bound the `Input` and `Output` references of an implementation, and
/// the measured outputs that its measurements name.
#[derive(Clone, Copy)]
pub(crate) struct Implemented {
    pub(crate) inputs: usize,
    pub(crate) outputs: usize,
    pub(crate) measured_outputs: usize,
}

impl Implemented {
    fn of(interface: &Interface<'_>) -> Result<Self, SpecError> {
        Ok(Self {
            inputs: interface.inputs()?.len(),
            outputs: interface.outputs()?.len(),
            measured_outputs: interface.measured_outputs()?.len(),
        })
    }

    /// An offchain reader without the interface bounds no interface index. Only
    /// [`Implementation::publishable`] checks an implementation for `publish`.
    #[cfg(not(target_os = "solana"))]
    pub(crate) const UNREAD: Self = Self { inputs: usize::MAX, outputs: usize::MAX, measured_outputs: usize::MAX };
}

/// An implementation that passed every check of `publish` against the interface version that it
/// implements. [`Implementation::publishable`] is its one constructor.
#[derive(Clone, Copy)]
pub struct Fits<'a> {
    implementation: Implementation<'a>,
    implements_inputs: u8,
}

impl<'a> Fits<'a> {
    pub fn implementation(&self) -> Implementation<'a> {
        self.implementation
    }

    /// The input count of the implemented version. A later minor declares its added inputs after
    /// these, and the implementation reads none of them.
    pub fn implements_inputs(&self) -> u8 {
        self.implements_inputs
    }
}

impl<'a> Implementation<'a> {
    /// Reads an implementation with the table checks of `publish`, which skip what the client hints
    /// hold. `implements` is the interface version that the implementation names. A reader that shows
    /// or uses a hint calls `Implementation::parse`.
    pub(crate) fn parse_for(bytes: &'a [u8], implements: &Interface<'_>) -> Result<Fits<'a>, SpecError> {
        let implementation = Self::parse_published(bytes)?;

        if implementation.implements() != implements.id() {
            return Err(SpecError::WrongInterface);
        }

        let implemented = Implemented::of(implements)?;
        implementation.validate_without_hints(implemented)?;
        let implements_inputs = u8::try_from(implemented.inputs).map_err(|_| SpecError::TooLarge)?;

        Ok(Fits { implementation, implements_inputs })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use crate::test_support::{Fixture, InterfaceFixture};
    use crate::wire::Checked;
    use crate::{AddressSource, Check, Implementation, Index, Interface, PostConditionV1, SpecError, ValueRef};

    /// The system transfer, with the recipient account, the amount segment and a postcondition
    /// reading the three inputs given.
    fn reading(recipient: u8, amount: u8, outflow: u8) -> Vec<u8> {
        let mut fixture = Fixture::system_transfer();
        let to = ValueRef::Input(Index::new(recipient));
        fixture.accounts[1].address = Checked::new(AddressSource::value(to));
        let amount = crate::Segment::reference(ValueRef::Input(Index::new(amount)), crate::Encoding::U64Le);
        fixture.segments[1] = crate::SegmentV1::new(amount);
        let from = ValueRef::Input(Index::new(outflow));
        fixture.post_conditions = vec![PostConditionV1::new(Check::NoOtherOutflows { from })];

        fixture.build()
    }

    fn token_transfer() -> Vec<u8> {
        InterfaceFixture::token_transfer().build()
    }

    #[test]
    fn refuses_an_interface_that_the_implementation_does_not_implement() {
        let mut other = InterfaceFixture::token_transfer();
        other.version.minor = crate::wire::PodU16::new(1);
        let other = other.build();

        let implementation = reading(1, 3, 0);
        let fits = Implementation::parse_for(&implementation, &Interface::parse(&other).unwrap());
        assert_eq!(fits.err(), Some(SpecError::WrongInterface));
    }

    proptest! {
        /// An implementation fits only when each input that it reads is one that the implemented
        /// version declares. `token.transfer` declares five.
        #[test]
        fn fits_only_below_the_input_count(recipient in 0u8..8, amount in 0u8..8, outflow in 0u8..8) {
            let interface = token_transfer();
            let interface = Interface::parse(&interface).unwrap();
            let implementation = reading(recipient, amount, outflow);
            let fits = Implementation::parse_for(&implementation, &interface);
            let declared = [recipient, amount, outflow].iter().all(|input| *input < 5);

            prop_assert_eq!(fits.is_ok(), declared, "{:?}", fits.err());
            if let Ok(fits) = fits {
                prop_assert_eq!(fits.implements_inputs(), 5);
            }
        }
    }
}
