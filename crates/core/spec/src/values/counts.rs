//! Checks that a `ValueRef` names an entry that exists.

use crate::{Place, SpecError, ValueRef};

/// The table lengths that bound a `ValueRef`. An interface has no accounts. An implementation's
/// input and output counts are those of the interface version that it implements.
#[derive(Clone, Copy)]
pub(crate) struct Counts {
    pub(crate) inputs: usize,
    /// An implementation's own inputs. An interface has none.
    pub(crate) implementation_inputs: usize,
    pub(crate) outputs: usize,
    pub(crate) accounts: usize,
    /// The interface's addresses. An implementation names only its own.
    pub(crate) addresses: usize,
    pub(crate) literals: usize,
    pub(crate) implementation_addresses: usize,
    pub(crate) implementation_literals: usize,
    /// Whether the place can name `{builder.bumps}`: only a program recipe's builder call can.
    pub(crate) bumps: bool,
}

impl Counts {
    pub(crate) fn check_value(self, value: ValueRef) -> Result<(), SpecError> {
        let below = |index: u8, count: usize| usize::from(index) < count;

        let exists = match value {
            ValueRef::None(_) | ValueRef::Payer(_) => true,
            ValueRef::Input(input) => below(input.into(), self.inputs),
            ValueRef::ImplementationInput(input) => below(input.into(), self.implementation_inputs),
            ValueRef::Output(output) => below(output.into(), self.outputs),
            ValueRef::Account(account) => below(account.into(), self.accounts),
            ValueRef::Address(address) => below(address.into(), self.addresses),
            ValueRef::Literal(literal) => below(literal.into(), self.literals),
            ValueRef::ImplementationAddress(address) => below(address.into(), self.implementation_addresses),
            ValueRef::ImplementationLiteral(literal) => below(literal.into(), self.implementation_literals),
            ValueRef::Bumps(_) | ValueRef::NestedCall(_) => self.bumps,
        };

        if !exists {
            return Err(SpecError::BadIndex);
        }

        Ok(())
    }
}

impl Counts {
    /// Fails unless `place` allows `value`, and `value` names an entry that exists.
    pub(crate) fn check_at(self, place: Place, value: ValueRef) -> Result<(), SpecError> {
        match place.allows(value) {
            true => self.check_value(value),
            false => Err(SpecError::BadIndex),
        }
    }
}

pub(crate) fn check_index(index: impl Into<u8>, len: usize) -> Result<(), SpecError> {
    if usize::from(index.into()) >= len {
        return Err(SpecError::BadIndex);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Index;

    fn counts() -> Counts {
        Counts {
            inputs: 2,
            implementation_inputs: 1,
            outputs: 1,
            accounts: 1,
            addresses: 0,
            literals: 0,
            implementation_addresses: 0,
            implementation_literals: 0,
            bumps: false,
        }
    }

    #[test]
    fn checks_each_source_against_its_table() {
        assert_eq!(counts().check_value(ValueRef::Input(Index::new(1))), Ok(()));
        assert_eq!(counts().check_value(ValueRef::Input(Index::new(2))), Err(SpecError::BadIndex));
        assert_eq!(counts().check_value(ValueRef::Output(Index::new(0))), Ok(()));
        assert_eq!(counts().check_value(ValueRef::Output(Index::new(1))), Err(SpecError::BadIndex));
        assert_eq!(counts().check_value(ValueRef::Address(Index::new(0))), Err(SpecError::BadIndex));
        assert_eq!(counts().check_value(ValueRef::ImplementationInput(Index::new(0))), Ok(()));
        assert_eq!(counts().check_value(ValueRef::ImplementationInput(Index::new(1))), Err(SpecError::BadIndex));
        assert_eq!(counts().check_value(ValueRef::BUMPS), Err(SpecError::BadIndex));
    }
}
