//! The inputs that an implementation declares itself (`DESIGN.md`, 4.21), such as the pool of an
//! Orca swap. Spec 1.14 adds them. Their fixed part follows the stated signers' fixed part in the
//! extension area.
//!
//! An implementation input is optional, and the implementation's message prints it, so the signed
//! text names each value. A client fills it from a read that the implementation binds, and a person
//! can state another value. An intent holds the implementation's inputs after the interface's.
//! `ValueSource::ImplementationInput` names one by its place in the implementation's table, so a
//! later interface minor that adds an input moves no implementation input.

use bytemuck::{Pod, Zeroable};

use super::applies_messages::AppliesMessagesDocV1;
use super::compute::ComputeDocV1;
use super::declarations::DeclarationsDocV1;
use super::landed::LandedDocV1;
use super::names::NamesDocV1;
use super::read_bindings::ReadBindingsDocV1;
use super::stated_signers::StatedSignersDocV1;
use super::view::Implementation;
use super::wire::RecipeKind;
use crate::counts::{check_index, Counts};
use crate::interface::INPUT_OPTIONAL;
use crate::region::Region;
use crate::{
    BaseType, InputKindV1, InputSource, InputSourceV1, InputV1, Placeholder, PoolRefV1, SpecError, TableRefV1,
    ValueRef, ValueRefV1, ValueSource, IMPLEMENTATION_INPUTS_MINOR,
};

/// `kinds` holds the label kind of each input that states one, as an interface's `input_kinds`
/// does. `sources` holds the `from` of each input that states one. Its `read` indexes the read
/// bindings.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ImplementationInputsDocV1 {
    pub inputs: TableRefV1,
    pub kinds: TableRefV1,
    pub sources: TableRefV1,
    pub binding_inputs: TableRefV1,
}

/// An input of the read implementation that read binding `binding` names, bound to an input of the
/// interface or of this implementation, or to a literal.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct BindingInputV1 {
    pub binding: u8,
    pub name: PoolRefV1,
    pub value: ValueRefV1,
}

const _: () = assert!(core::mem::size_of::<ImplementationInputsDocV1>() == 12);
const _: () = assert!(core::mem::offset_of!(ImplementationInputsDocV1, kinds) == 3);
const _: () = assert!(core::mem::offset_of!(ImplementationInputsDocV1, sources) == 6);
const _: () = assert!(core::mem::offset_of!(ImplementationInputsDocV1, binding_inputs) == 9);
const _: () = assert!(core::mem::align_of::<ImplementationInputsDocV1>() == 1);
const _: () = assert!(core::mem::size_of::<BindingInputV1>() == 7);
const _: () = assert!(core::mem::offset_of!(BindingInputV1, name) == 1);
const _: () = assert!(core::mem::offset_of!(BindingInputV1, value) == 5);
const _: () = assert!(core::mem::align_of::<BindingInputV1>() == 1);

/// A decoded [`BindingInputV1`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingInput {
    pub binding: u8,
    pub name: PoolRefV1,
    pub value: ValueRef,
}

impl TryFrom<BindingInputV1> for BindingInput {
    type Error = SpecError;

    fn try_from(wire: BindingInputV1) -> Result<Self, Self::Error> {
        Ok(Self { binding: wire.binding, name: wire.name, value: ValueRef::try_from(wire.value)? })
    }
}

impl From<BindingInput> for BindingInputV1 {
    fn from(input: BindingInput) -> Self {
        Self { binding: input.binding, name: input.name, value: input.value.into() }
    }
}

impl<'a> Implementation<'a> {
    /// The implementation inputs' fixed part, or none before spec 1.14.
    pub fn implementation_inputs_doc(&self) -> Result<Option<&'a ImplementationInputsDocV1>, SpecError> {
        if self.spec_minor() < IMPLEMENTATION_INPUTS_MINOR {
            return Ok(None);
        }

        let offset = [
            self.recipe_extension_len()?,
            core::mem::size_of::<NamesDocV1>(),
            core::mem::size_of::<LandedDocV1>(),
            core::mem::size_of::<ComputeDocV1>(),
            core::mem::size_of::<ReadBindingsDocV1>(),
            core::mem::size_of::<AppliesMessagesDocV1>(),
            core::mem::size_of::<DeclarationsDocV1>(),
            core::mem::size_of::<StatedSignersDocV1>(),
        ]
        .into_iter()
        .fold(0usize, usize::saturating_add);

        Region::new(self.extension()).fixed(offset).map(Some)
    }

    /// The inputs that the implementation declares, in order. An intent holds them after the
    /// interface's inputs.
    pub fn implementation_inputs(&self) -> Result<&'a [InputV1], SpecError> {
        match self.implementation_inputs_doc()? {
            Some(doc) => self.table(doc.inputs),
            None => Ok(&[]),
        }
    }

    pub fn implementation_input_kinds(&self) -> Result<&'a [InputKindV1], SpecError> {
        match self.implementation_inputs_doc()? {
            Some(doc) => self.table(doc.kinds),
            None => Ok(&[]),
        }
    }

    /// The label kind of implementation input `input`, such as `pool`.
    pub fn implementation_input_kind(&self, input: u8) -> Result<Option<&'a str>, SpecError> {
        let kinds = self.implementation_input_kinds()?;
        let Some(entry) = kinds.iter().find(|entry| entry.input == input) else { return Ok(None) };

        core::str::from_utf8(self.text(entry.kind)?).map(Some).map_err(|_| SpecError::BadCode)
    }

    pub fn implementation_input_sources(&self) -> Result<&'a [InputSourceV1], SpecError> {
        match self.implementation_inputs_doc()? {
            Some(doc) => self.table(doc.sources),
            None => Ok(&[]),
        }
    }

    /// The source of implementation input `input`, or `None` when only a person states it. A
    /// `From` source's `read` indexes [`Self::read_bindings`].
    pub fn implementation_input_source(&self, input: u8) -> Result<Option<InputSource>, SpecError> {
        let sources = self.implementation_input_sources()?;

        sources.iter().find(|entry| entry.input == input).map(InputSourceV1::source).transpose()
    }

    pub fn binding_inputs(&self) -> Result<&'a [BindingInputV1], SpecError> {
        match self.implementation_inputs_doc()? {
            Some(doc) => self.table(doc.binding_inputs),
            None => Ok(&[]),
        }
    }

    /// The inputs that read binding `binding` binds, in order.
    pub fn bound_inputs(
        &self,
        binding: u8,
    ) -> Result<impl Iterator<Item = Result<BindingInput, SpecError>> + 'a, SpecError> {
        let inputs = self.binding_inputs()?;

        Ok(inputs.iter().filter(move |input| input.binding == binding).map(|input| BindingInput::try_from(*input)))
    }

    /// The rules of spec 1.14 that a document can show alone. A name that the interface also
    /// declares, and the type of a `from`, need other documents, so the compiler and the engine
    /// check them.
    pub(super) fn validate_implementation_inputs(&self, counts: Counts) -> Result<(), SpecError> {
        let inputs = self.implementation_inputs()?;

        if !inputs.is_empty() && matches!(self.recipe()?, RecipeKind::Flow | RecipeKind::Shielded) {
            return Err(SpecError::BadRecipe);
        }

        inputs.iter().enumerate().try_for_each(|(position, input)| self.check_implementation_input(position, input))?;
        self.check_message_prints_inputs(inputs.len())?;
        self.check_implementation_input_kinds(inputs.len())?;
        self.check_implementation_input_sources(inputs.len())?;

        let binding_inputs = self.binding_inputs()?;

        binding_inputs.iter().enumerate().try_for_each(|(position, entry)| {
            let input = BindingInput::try_from(*entry)?;
            let repeated = binding_inputs
                .iter()
                .skip(position.saturating_add(1))
                .any(|other| other.binding == input.binding && self.text(other.name) == self.text(input.name));

            if repeated {
                return Err(SpecError::BadIndex);
            }

            self.check_binding_input(counts, input)
        })
    }

    /// An implementation input is optional, is not a signer, and has no amount display. Its name is
    /// an id part that no earlier implementation input takes.
    fn check_implementation_input(&self, position: usize, input: &InputV1) -> Result<(), SpecError> {
        let name = crate::name::check_id_part(self.text(input.name)?)?;
        let inputs = self.implementation_inputs()?;
        let repeated = inputs.iter().take(position).any(|other| self.text(other.name) == Ok(name.as_bytes()));
        let value_type = input.value_type()?;
        let intent = matches!(value_type.base, BaseType::Intent | BaseType::StatedIntent);

        if repeated || input.flags != INPUT_OPTIONAL || intent || input.amount_mint()?.source != ValueSource::None {
            return Err(SpecError::BadCode);
        }

        Ok(())
    }

    /// Rule 3 of spec 1.14: the message prints every implementation input, so the registry refuses
    /// at `publish` an implementation that hides one.
    fn check_message_prints_inputs(&self, count: usize) -> Result<(), SpecError> {
        let message = self.message()?;

        (0..count).try_for_each(|position| {
            let input = u8::try_from(position).map_err(|_| SpecError::OutOfBounds)?;
            let printed = message.placeholders().any(|found| found == Ok(Placeholder::ImplementationInput(input)));

            match printed {
                true => Ok(()),
                false => Err(SpecError::BadIndex),
            }
        })
    }

    fn check_implementation_input_kinds(&self, count: usize) -> Result<(), SpecError> {
        let kinds = self.implementation_input_kinds()?;

        kinds.iter().enumerate().try_for_each(|(position, entry)| {
            let repeated = kinds.iter().skip(position.saturating_add(1)).any(|other| other.input == entry.input);
            let text = core::str::from_utf8(self.text(entry.kind)?).map_err(|_| SpecError::BadCode)?;

            match usize::from(entry.input) < count && !repeated && crate::labels::check_kind(text).is_ok() {
                true => Ok(()),
                false => Err(SpecError::BadIndex),
            }
        })
    }

    /// Each source is a `from` of a read that the implementation binds, and names an output by an
    /// id part. An input has one source at most.
    fn check_implementation_input_sources(&self, count: usize) -> Result<(), SpecError> {
        let sources = self.implementation_input_sources()?;
        let bindings = self.read_bindings()?.len();

        sources.iter().enumerate().try_for_each(|(position, entry)| {
            check_index(entry.input, count)?;
            let repeated = sources.iter().skip(position.saturating_add(1)).any(|other| other.input == entry.input);

            let InputSource::From { read, output } = entry.source()? else { return Err(SpecError::BadCode) };
            check_index(read, bindings)?;

            match !repeated && crate::is_id_part(self.text(output)?) {
                true => Ok(()),
                false => Err(SpecError::BadIndex),
            }
        })
    }

    /// A bound value is an input of the interface or of this implementation, or a literal.
    fn check_binding_input(&self, counts: Counts, input: BindingInput) -> Result<(), SpecError> {
        check_index(input.binding, self.read_bindings()?.len())?;
        crate::name::check_id_part(self.text(input.name)?)?;
        counts.check_value(input.value)?;

        match input.value.source {
            ValueSource::Input | ValueSource::ImplementationInput | ValueSource::Literal => Ok(()),
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Address
            | ValueSource::Bumps
            | ValueSource::StepOutput
            | ValueSource::StepFact
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::StatedBuild => Err(SpecError::BadIndex),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Fixture, OwnInputs};
    use crate::wire::{DocumentRefV1, ReadBindingV1};
    use crate::{InputKindV1, ValueType};
    use proptest::prelude::*;

    const ADDRESS: u8 = 12;

    /// A SOL transfer with an own input `pool`, which the bound `route` read fills and the message
    /// prints.
    fn with_pool() -> Fixture {
        let mut fixture = Fixture::system_transfer();
        fixture.message = fixture.text(b"transfer {i3} lamports from {i0} to {i1} in pool {x0}");
        let pool = fixture.text(b"pool");
        let route = fixture.text(b"route");
        let route_name = fixture.text(b"orca.route");
        let sell = fixture.text(b"sell");
        let kind = fixture.text(b"pool");

        fixture.own_inputs = OwnInputs {
            read_bindings: vec![ReadBindingV1 {
                read: route,
                implementation: DocumentRefV1 { name: route_name, ..DocumentRefV1::default() },
            }],
            inputs: vec![InputV1 { name: pool, value_type: ADDRESS, flags: INPUT_OPTIONAL, ..InputV1::default() }],
            kinds: vec![InputKindV1 { input: 0, kind }],
            sources: vec![InputSourceV1::new(0, InputSource::From { read: 0, output: pool })],
            binding_inputs: vec![BindingInputV1 {
                binding: 0,
                name: sell,
                value: ValueRefV1 { source: ValueSource::Input.into(), index: 0 },
            }],
        };

        fixture
    }

    fn parse(fixture: &Fixture) -> Result<(), SpecError> {
        Implementation::parse(&fixture.build()).map(|_| ())
    }

    #[test]
    fn reads_an_own_input_its_kind_its_source_and_a_bound_input() {
        let fixture = with_pool();
        let bytes = fixture.build();
        let implementation = Implementation::parse(&bytes).unwrap();

        let pool = implementation.implementation_inputs().unwrap().first().copied().unwrap();
        assert_eq!(implementation.text(pool.name).unwrap(), b"pool");
        assert_eq!(pool.value_type(), ValueType::try_from(ADDRESS));
        assert_eq!(implementation.implementation_input_kind(0), Ok(Some("pool")));
        assert!(matches!(implementation.implementation_input_source(0), Ok(Some(InputSource::From { read: 0, .. }))));

        let bound: Vec<_> = implementation.bound_inputs(0).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(bound.len(), 1);
        assert_eq!(bound.first().unwrap().value, ValueRef { source: ValueSource::Input, index: 0 });
        assert_eq!(implementation.bound_inputs(1).unwrap().count(), 0);
    }

    #[test]
    fn refuses_an_own_input_that_the_message_does_not_print() {
        let mut fixture = with_pool();
        fixture.message = fixture.text(b"transfer {i3} lamports from {i0} to {i1}");

        assert_eq!(parse(&fixture), Err(SpecError::BadIndex));
    }

    #[test]
    fn refuses_an_own_input_that_is_required_or_signs() {
        for flags in [0, INPUT_OPTIONAL | 1, INPUT_OPTIONAL | 4, INPUT_OPTIONAL | 8] {
            let mut fixture = with_pool();
            fixture.own_inputs.inputs.first_mut().unwrap().flags = flags;

            assert_eq!(parse(&fixture), Err(SpecError::BadCode), "flags {flags}");
        }
    }

    #[test]
    fn refuses_an_own_input_with_an_amount_display() {
        let mut fixture = with_pool();
        fixture.own_inputs.inputs.first_mut().unwrap().amount_mint = ValueRefV1 { source: 1, index: 2 };

        assert_eq!(parse(&fixture), Err(SpecError::BadCode));
    }

    #[test]
    fn refuses_a_reference_to_an_own_input_that_does_not_exist() {
        let mut fixture = Fixture::system_transfer();
        fixture.message = fixture.text(b"transfer {i3} lamports from {i0} to {i1} in pool {x0}");
        assert_eq!(parse(&fixture), Err(SpecError::BadIndex));

        let mut fixture = with_pool();
        fixture.message = fixture.text(b"transfer {i3} lamports from {i0} to {i1} in pool {x0} {x1}");
        assert_eq!(parse(&fixture), Err(SpecError::BadIndex));
    }

    #[test]
    fn refuses_a_source_that_is_not_a_bound_read() {
        let mut fixture = with_pool();
        let output = fixture.own_inputs.inputs.first().unwrap().name;
        fixture.own_inputs.sources = vec![InputSourceV1::new(0, InputSource::From { read: 1, output })];
        assert_eq!(parse(&fixture), Err(SpecError::BadIndex));

        let literal = ValueRef { source: ValueSource::Input, index: 1 };
        fixture.own_inputs.sources = vec![InputSourceV1::new(0, InputSource::Default(literal))];
        assert_eq!(parse(&fixture), Err(SpecError::BadCode));

        fixture.own_inputs.sources = vec![InputSourceV1::new(0, InputSource::New)];
        assert_eq!(parse(&fixture), Err(SpecError::BadCode));
    }

    #[test]
    fn a_bound_input_is_an_input_or_a_literal() {
        let mut fixture = with_pool();
        let entry = fixture.own_inputs.binding_inputs.first_mut().unwrap();
        entry.value = ValueRefV1 { source: ValueSource::ImplementationInput.into(), index: 0 };
        assert_eq!(parse(&fixture), Ok(()));

        let entry = fixture.own_inputs.binding_inputs.first_mut().unwrap();
        entry.value = ValueRefV1 { source: ValueSource::Account.into(), index: 0 };
        assert_eq!(parse(&fixture), Err(SpecError::BadIndex));

        let entry = fixture.own_inputs.binding_inputs.first_mut().unwrap();
        entry.value = ValueRefV1 { source: ValueSource::Input.into(), index: 0 };
        entry.binding = 1;
        assert_eq!(parse(&fixture), Err(SpecError::BadIndex));
    }

    #[test]
    fn refuses_two_own_inputs_of_one_name() {
        let mut fixture = with_pool();
        fixture.message = fixture.text(b"transfer {i3} lamports from {i0} to {i1} in pool {x0} and {x1}");
        let pool = *fixture.own_inputs.inputs.first().unwrap();
        fixture.own_inputs.inputs.push(pool);

        assert_eq!(parse(&fixture), Err(SpecError::BadCode));
    }

    fn value_source() -> impl Strategy<Value = ValueSource> {
        (0u8..=13).prop_filter_map("a known source", |code| ValueSource::try_from(code).ok())
    }

    fn name() -> impl Strategy<Value = String> {
        "[a-z][a-zA-Z0-9]{0,7}"
    }

    proptest! {
        #[test]
        fn arbitrary_binding_input_bytes_never_panic(bytes in proptest::array::uniform7(any::<u8>())) {
            let wire: BindingInputV1 = bytemuck::cast(bytes);

            let _ = BindingInput::try_from(wire);
        }

        #[test]
        fn a_binding_input_round_trips(
            binding in any::<u8>(),
            offset in any::<u16>(),
            len in any::<u16>(),
            source in value_source(),
            index in any::<u8>(),
        ) {
            let name = PoolRefV1 { offset: crate::PodU16::new(offset), len: crate::PodU16::new(len) };
            let input = BindingInput { binding, name, value: ValueRef { source, index } };

            prop_assert_eq!(BindingInput::try_from(BindingInputV1::from(input)), Ok(input));
        }

        #[test]
        fn an_implementation_with_arbitrary_bytes_never_panics(
            edits in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..8),
        ) {
            let mut bytes = with_pool().build();
            let len = bytes.len();

            for (at, byte) in edits {
                if let Some(slot) = bytes.get_mut(at.checked_rem(len).unwrap_or_default()) {
                    *slot = byte;
                }
            }

            if let Ok(implementation) = Implementation::parse(&bytes) {
                prop_assert!(implementation.implementation_inputs().is_ok());
                prop_assert!(implementation.bound_inputs(0).is_ok_and(|mut inputs| inputs.all(|input| input.is_ok())));
            }
        }

        #[test]
        fn valid_own_inputs_round_trip(names in proptest::collection::btree_set(name(), 1..=4), types in proptest::collection::vec(1u8..=14, 4)) {
            let mut fixture = Fixture::system_transfer();
            let placeholders: String = (0..names.len()).map(|index| format!(" {{x{index}}}")).collect();
            fixture.message = fixture.text(format!("transfer {{i3}} lamports from {{i0}} to {{i1}} with{placeholders}").as_bytes());
            let written: Vec<(String, u8)> = names.iter().cloned().zip(types).collect();
            fixture.own_inputs.inputs = written
                .iter()
                .map(|(name, value_type)| {
                    let name = fixture.text(name.as_bytes());

                    InputV1 { name, value_type: *value_type, flags: INPUT_OPTIONAL, ..InputV1::default() }
                })
                .collect();

            let bytes = fixture.build();
            let implementation = Implementation::parse(&bytes).unwrap();
            let read: Vec<(String, u8)> = implementation
                .implementation_inputs()
                .unwrap()
                .iter()
                .map(|input| (String::from_utf8(implementation.text(input.name).unwrap().to_vec()).unwrap(), input.value_type))
                .collect();

            prop_assert_eq!(read, written);
        }
    }

    #[test]
    fn a_binding_input_refuses_an_unknown_source() {
        let wire = BindingInputV1 { value: ValueRefV1 { source: 14, index: 0 }, ..BindingInputV1::default() };

        assert_eq!(BindingInput::try_from(wire), Err(SpecError::BadCode));
    }
}
