//! The inputs of an intent: the interface's inputs, then the implementation's own (spec 1.14). An
//! intent holds `n + m` values in that order, where `n` is the count of the pinned interface
//! version. This type owns the map from a `ValueRef` to a place in the intent.

use crate::{
    Implementation, InputV1, Intent, Interface, SpecError, ValueRef, ValueSource, IMPLEMENTATION_INPUTS_MINOR,
};

#[derive(Clone, Copy)]
pub struct InputSchema<'a> {
    pub interface: Interface<'a>,
    pub implementation: Implementation<'a>,
}

/// A declared input and the place of its value in the intent.
#[derive(Clone, Copy, Debug)]
pub struct InputField<'a> {
    pub declaration: &'a InputV1,
    pub name: &'a [u8],
    pub position: u8,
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

    /// The intent holds one value for each input, and states spec 1.14 when it holds any
    /// implementation input. An older reader then refuses it.
    pub fn check_intent(&self, intent: &Intent<'_>) -> Result<(), SpecError> {
        let own_inputs = !self.implementation.implementation_inputs()?.is_empty();

        if intent.inputs()?.len() != self.len()? || (own_inputs && intent.spec_minor() < IMPLEMENTATION_INPUTS_MINOR) {
            return Err(SpecError::LengthMismatch);
        }

        Ok(())
    }

    /// The input that `value` names. Any source other than an input is `BadIndex`.
    pub fn field(&self, value: ValueRef) -> Result<InputField<'a>, SpecError> {
        let index = usize::from(value.index);
        let interface_inputs = self.interface.inputs()?;

        let (declaration, name, position) = match value.source {
            ValueSource::Input => {
                let declaration = interface_inputs.get(index).ok_or(SpecError::BadIndex)?;

                (declaration, self.interface.text(declaration.name)?, index)
            }
            ValueSource::ImplementationInput => {
                let declaration = self.implementation.implementation_inputs()?.get(index).ok_or(SpecError::BadIndex)?;
                let position = interface_inputs.len().checked_add(index).ok_or(SpecError::OutOfBounds)?;

                (declaration, self.implementation.text(declaration.name)?, position)
            }
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Address
            | ValueSource::Literal
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::StatedBuild => return Err(SpecError::BadIndex),
        };
        let position = u8::try_from(position).map_err(|_| SpecError::OutOfBounds)?;

        Ok(InputField { declaration, name, position })
    }

    /// The borsh bytes that `intent` holds for the input that `value` names.
    pub fn value(&self, intent: &Intent<'a>, value: ValueRef) -> Result<&'a [u8], SpecError> {
        intent.input(self.field(value)?.position)
    }

    /// The input at place `position` of the intent.
    pub fn at(&self, position: u8) -> Result<ValueRef, SpecError> {
        let interface_inputs = self.interface.inputs()?.len();

        let value = match usize::from(position).checked_sub(interface_inputs) {
            None => ValueRef { source: ValueSource::Input, index: position },
            Some(index) => {
                let index = u8::try_from(index).map_err(|_| SpecError::OutOfBounds)?;

                ValueRef { source: ValueSource::ImplementationInput, index }
            }
        };

        self.field(value).map(|_| value)
    }

    /// Every input, in the order of the intent.
    pub fn references(&self) -> Result<impl Iterator<Item = ValueRef> + 'a, SpecError> {
        let interface = self.interface.inputs()?.len();
        let implementation = self.implementation.implementation_inputs()?.len();
        let reference = |source| move |index| ValueRef { source, index };
        let interface = (0u8..).take(interface).map(reference(ValueSource::Input));
        let implementation = (0u8..).take(implementation).map(reference(ValueSource::ImplementationInput));

        Ok(interface.chain(implementation))
    }

    /// The input of the name `name`: the interface's first, then the implementation's (spec 1.14,
    /// rule 2).
    pub fn find(&self, name: &[u8]) -> Result<Option<ValueRef>, SpecError> {
        let named = |text: Result<&[u8], SpecError>| text.is_ok_and(|text| text == name);
        let interface = self.interface.inputs()?.iter().position(|input| named(self.interface.text(input.name)));
        let implementation = self.implementation.implementation_inputs()?;
        let own = implementation.iter().position(|input| named(self.implementation.text(input.name)));

        let found = match (interface, own) {
            (Some(index), _) => Some((ValueSource::Input, index)),
            (None, Some(index)) => Some((ValueSource::ImplementationInput, index)),
            (None, None) => None,
        };

        found
            .map(|(source, index)| {
                u8::try_from(index).map(|index| ValueRef { source, index }).map_err(|_| SpecError::OutOfBounds)
            })
            .transpose()
    }

    /// The label kind of the input that `value` names, such as `pool`.
    pub fn kind(&self, value: ValueRef) -> Result<Option<&'a str>, SpecError> {
        match value.source {
            ValueSource::Input => self.interface.input_kind(value.index),
            ValueSource::ImplementationInput => self.implementation.implementation_input_kind(value.index),
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Address
            | ValueSource::Literal
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::StatedBuild => Err(SpecError::BadIndex),
        }
    }

    /// An implementation input does not take the name of an interface input (spec 1.14, rule 1).
    pub fn check_names(&self) -> Result<(), SpecError> {
        self.implementation.implementation_inputs()?.iter().try_for_each(|input| {
            let name = self.implementation.text(input.name)?;
            let taken = self.interface.inputs()?.iter().any(|other| self.interface.text(other.name) == Ok(name));

            match taken {
                true => Err(SpecError::NameMismatch),
                false => Ok(()),
            }
        })
    }
}
