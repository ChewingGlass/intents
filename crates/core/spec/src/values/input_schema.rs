//! The inputs of an intent: the interface's inputs, then the implementation's own. An
//! intent holds `n + m` values in that order, where `n` is the count of the pinned interface
//! version. This type owns the map from a `ValueRef` to a place in the intent.

use crate::wire::IntentInputs;
use crate::{Implementation, Index, InputV1, Intent, Interface, SpecError, ValueRef};

#[derive(Clone, Copy)]
pub struct InputSchema<'a> {
    pub interface: Interface<'a>,
    pub implementation: Implementation<'a>,
}

/// A declared input and the place of its value in the intent.
#[derive(Clone, Copy, Debug)]
pub struct InputField<'a> {
    pub declaration: &'a InputV1,
    pub position: Index<IntentInputs>,
}

impl<'a> InputSchema<'a> {
    pub fn new(interface: Interface<'a>, implementation: Implementation<'a>) -> Self {
        Self { interface, implementation }
    }

    /// The count of values that an intent of these documents holds.
    pub fn len(&self) -> Result<usize, SpecError> {
        let interface = self.interface.inputs()?.len();

        interface.checked_add(self.implementation.implementation_inputs()?.len()).ok_or(SpecError::OutOfBounds)
    }

    pub fn is_empty(&self) -> Result<bool, SpecError> {
        self.len().map(|len| len == 0)
    }

    /// The intent holds one value for each input.
    pub fn check_intent(&self, intent: &Intent<'_>) -> Result<(), SpecError> {
        if intent.intent_inputs()?.len() != self.len()? {
            return Err(SpecError::LengthMismatch);
        }

        Ok(())
    }

    /// The input that `value` names. Any source other than an input is `BadIndex`.
    pub fn field(&self, value: ValueRef) -> Result<InputField<'a>, SpecError> {
        match value {
            ValueRef::Input(input) => {
                let declaration = self.interface.entry(input)?;

                Ok(InputField { declaration, position: input.into() })
            }
            ValueRef::ImplementationInput(input) => {
                let declaration = self.implementation.entry(input)?;
                let interface_inputs = self.interface.inputs()?.len();
                let position = interface_inputs.checked_add(usize::from(input)).ok_or(SpecError::OutOfBounds)?;
                let position = Index::new(u8::try_from(position).map_err(|_| SpecError::OutOfBounds)?);

                Ok(InputField { declaration, position })
            }
            ValueRef::None(_)
            | ValueRef::Output(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Address(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::IntentInterface(_)
            | ValueRef::IntentImplementation(_)
            | ValueRef::StatedBuild(_) => Err(SpecError::BadIndex),
        }
    }

    /// The name of the input that `value` names.
    pub fn name(&self, value: ValueRef) -> Result<&'a [u8], SpecError> {
        let declaration = self.field(value)?.declaration;

        match matches!(value, ValueRef::ImplementationInput(_)) {
            true => self.implementation.text(declaration.name),
            false => self.interface.text(declaration.name),
        }
    }

    /// The borsh bytes that `intent` holds for the input that `value` names.
    pub fn value(&self, intent: &Intent<'a>, value: ValueRef) -> Result<&'a [u8], SpecError> {
        intent.input(self.field(value)?.position)
    }

    /// Every input, in the order of the intent.
    pub fn references(&self) -> Result<impl Iterator<Item = ValueRef> + 'a, SpecError> {
        let interface = self.interface.inputs()?.len();
        let implementation = self.implementation.implementation_inputs()?.len();
        let interface = (0u8..).take(interface).map(|input| ValueRef::Input(Index::new(input)));
        let implementation = (0u8..).take(implementation).map(|input| ValueRef::ImplementationInput(Index::new(input)));

        Ok(interface.chain(implementation))
    }

    /// An implementation input does not take the name of an interface input (rule 1).
    pub fn check_names(&self) -> Result<(), SpecError> {
        let implementation_pool = self.implementation.pool()?;
        let interface_pool = self.interface.pool()?;
        let interface_inputs = self.interface.inputs()?;

        self.implementation.implementation_inputs()?.iter().try_for_each(|input| {
            let name = implementation_pool.text(input.name)?;
            let taken = interface_inputs.iter().any(|other| interface_pool.text(other.name) == Ok(name));

            match taken {
                true => Err(SpecError::NameMismatch),
                false => Ok(()),
            }
        })
    }
}
