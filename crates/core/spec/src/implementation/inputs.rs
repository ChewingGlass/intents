//! The inputs that an implementation declares itself (`DESIGN.md`, 4.21), such as the pool of an
//! Orca swap.
//!
//! An implementation input is optional, and the implementation's message prints it, so the signed
//! text names each value. A client fills it from a read of the interface that the implementation
//! binds, and a person can state another value. An intent holds the implementation's inputs after the interface's.
//! `ValueRef::ImplementationInput` names one by its place in the implementation's table, so a
//! later interface minor that adds an input moves no implementation input.

use crate::Entry;
use bytemuck::{Pod, Zeroable};

use super::entries::RecipeKind;
use super::view::Implementation;
use crate::wire::region::Pool;
use crate::wire::{ImplementationInputs, Index, ReadBindings};
#[cfg(not(target_os = "solana"))]
use crate::{
    values::counts::{check_index, Counts},
    values::input_checks::check_implementation_input_kinds,
    wire::repeat::repeated_after,
};
use crate::{BaseType, InputFlags, InputV1, Placeholder, SpecError, Text};

/// The kind of the suggestions for implementation input `input`, such as `pool`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct ImplementationInputKindV1 {
    pub input: Index<ImplementationInputs>,
    pub kind: Text,
}

/// The output of a read binding that a client fills implementation input `input` from. A person
/// can state another value.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct ImplementationSourcedInputV1 {
    pub input: Index<ImplementationInputs>,
    pub read: Index<ReadBindings>,
    pub output: Text,
}

const _: () = assert!(core::mem::size_of::<ImplementationInputKindV1>() == 5);
const _: () = assert!(core::mem::align_of::<ImplementationInputKindV1>() == 1);

impl<'a> Implementation<'a> {
    /// The label kind of implementation input `input`, such as `pool`.
    #[cfg(not(target_os = "solana"))]
    pub fn implementation_input_kind(&self, input: Index<ImplementationInputs>) -> Result<Option<&'a str>, SpecError> {
        let kinds = self.implementation_input_kinds()?;
        let Some(entry) = kinds.iter().find(|entry| entry.input == input) else { return Ok(None) };

        core::str::from_utf8(self.text(entry.kind)?).map(Some).map_err(|_| SpecError::BadCode)
    }

    /// The source of implementation input `input`, or `None` when only a person states it.
    #[cfg(not(target_os = "solana"))]
    pub fn implementation_input_source(
        &self,
        input: Index<ImplementationInputs>,
    ) -> Result<Option<&'a ImplementationSourcedInputV1>, SpecError> {
        Ok(self.implementation_input_sources()?.iter().find(|entry| entry.input == input))
    }

    /// The rules of implementation inputs that a document can show alone. A name that the interface also
    /// declares, and the type of a `from`, need other documents, so the compiler and the engine
    /// check them. The kinds and the sources are client hints, which `check_implementation_input_hints`
    /// checks.
    pub(super) fn validate_implementation_inputs(&self) -> Result<(), SpecError> {
        let inputs = self.implementation_inputs()?;

        if !inputs.is_empty() && self.recipe()? == RecipeKind::Shielded {
            return Err(SpecError::BadRecipe);
        }

        let pool = self.pool()?;

        inputs
            .iter()
            .enumerate()
            .try_for_each(|(position, input)| check_implementation_input(pool, inputs, position, input))?;
        self.check_message_prints_inputs(inputs.len())
    }

    /// The label kind and the source of each implementation input, and the inputs of each read
    /// binding.
    #[cfg(not(target_os = "solana"))]
    pub(super) fn check_implementation_input_hints(&self, counts: Counts) -> Result<(), SpecError> {
        let inputs = self.implementation_inputs()?.len();

        check_implementation_input_kinds(self, self.implementation_input_kinds()?, inputs)?;
        self.check_implementation_input_sources(inputs)?;
        self.validate_read_inputs(counts)
    }

    /// Rule 3 of implementation inputs: the message prints every implementation input, so the registry refuses
    /// at `publish` an implementation that hides one.
    fn check_message_prints_inputs(&self, count: usize) -> Result<(), SpecError> {
        if count == 0 {
            return Ok(());
        }

        let printed = self.message()?.placeholders().fold(0u64, |printed, found| {
            let Ok(Placeholder::ImplementationInput(input)) = found else { return printed };

            printed | 1u64.checked_shl(u32::from(u8::from(input))).unwrap_or(0)
        });
        let count = u32::try_from(count).map_err(|_| SpecError::OutOfBounds)?;
        let all = 1u64.checked_shl(count).map_or(u64::MAX, |bit| bit.saturating_sub(1));

        match printed & all == all {
            true => Ok(()),
            false => Err(SpecError::BadIndex),
        }
    }

    /// Each source is a `from` of a read that the implementation binds, and names an output by an
    /// id part.
    #[cfg(not(target_os = "solana"))]
    fn check_implementation_input_sources(&self, count: usize) -> Result<(), SpecError> {
        let sources = self.implementation_input_sources()?;
        let repeated = (0..sources.len()).any(|position| repeated_after(sources, position, |entry| entry.input));

        if repeated {
            return Err(SpecError::BadIndex);
        }

        sources.iter().try_for_each(|entry| {
            check_index(entry.input, count)?;
            self.entry(entry.read)?;

            match crate::is_id_part(self.text(entry.output)?) {
                true => Ok(()),
                false => Err(SpecError::BadIndex),
            }
        })
    }
}

/// An implementation input is optional, is not a signer, and has no amount display. Its name is
/// an id part that no earlier implementation input takes.
fn check_implementation_input(
    pool: Pool<'_>,
    inputs: &[InputV1],
    position: usize,
    input: &InputV1,
) -> Result<(), SpecError> {
    let name = crate::wire::name::check_id_part(pool.text(input.name)?)?;
    let repeated = inputs.iter().take(position).any(|other| pool.text(other.name) == Ok(name.as_bytes()));
    let value_type = input.value_type()?;
    let intent = matches!(value_type.base, BaseType::Intent | BaseType::StatedIntent);

    if repeated || input.flags != InputFlags::OPTIONAL || intent || !input.amount_mint()?.is_none() {
        return Err(SpecError::BadCode);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Fixture, OwnInputs};
    use crate::{DocumentRefV1, Index, Range, ReadBindingV1, ReadInputV1, ValueRef, ValueType};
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
                inputs: Range::new(0, 1),
            }],
            inputs: vec![InputV1 {
                name: pool,
                value_type: crate::wire::Checked::new(ValueType::try_from(ADDRESS).unwrap()),
                flags: InputFlags::OPTIONAL,
                ..InputV1::default()
            }],
            kinds: vec![ImplementationInputKindV1 { input: Index::new(0), kind }],
            sources: vec![ImplementationSourcedInputV1 { input: Index::new(0), read: Index::new(0), output: pool }],
            read_inputs: vec![ReadInputV1 { name: sell, value: ValueRef::Input(Index::new(0)).into() }],
        };

        fixture
    }

    fn parse(fixture: &Fixture) -> Result<(), SpecError> {
        Implementation::parse(&fixture.build()).map(|_| ())
    }

    fn publish(fixture: &Fixture) -> Result<(), SpecError> {
        let interface = crate::test_support::InterfaceFixture::token_transfer().build();
        let interface = crate::Interface::parse(&interface).unwrap();

        Implementation::parse_for(&fixture.build(), &interface).map(|_| ())
    }

    #[test]
    fn reads_an_own_input_its_kind_its_source_and_a_bound_input() {
        let fixture = with_pool();
        let bytes = fixture.build();
        let implementation = Implementation::parse(&bytes).unwrap();

        let pool = implementation.implementation_inputs().unwrap().first().copied().unwrap();
        assert_eq!(implementation.text(pool.name).unwrap(), b"pool");
        assert_eq!(pool.value_type(), ValueType::try_from(ADDRESS));
        assert_eq!(implementation.implementation_input_kind(Index::new(0)), Ok(Some("pool")));
        assert!(
            matches!(implementation.implementation_input_source(Index::new(0)), Ok(Some(source)) if u8::from(source.read) == 0)
        );

        let binding = implementation.read_bindings().unwrap().first().copied().unwrap();
        let bound = implementation.read_inputs(&binding).unwrap();
        assert_eq!(bound.len(), 1);
        assert_eq!((bound.first().unwrap().value).get(), Ok(ValueRef::Input(Index::new(0))));
    }

    /// An own input that the message does not print would let the signed text hide a value that
    /// the recipe reads, so `publish` refuses it, not only the offchain readers.
    #[test]
    fn publish_refuses_an_own_input_that_the_message_hides() {
        let mut fixture = with_pool();
        fixture.message = fixture.text(b"transfer {i3} lamports from {i0} to {i1}");

        assert_eq!(publish(&fixture), Err(SpecError::BadIndex));
        assert_eq!(parse(&fixture), Err(SpecError::BadIndex));
    }

    #[test]
    fn refuses_an_own_input_that_is_required_or_signs() {
        for flags in [0, 2 | 1, 2 | 4, 2 | 8] {
            let mut fixture = with_pool();
            fixture.own_inputs.inputs.first_mut().unwrap().flags = InputFlags::from_bits(flags);

            assert_eq!(publish(&fixture), Err(SpecError::BadCode), "flags {flags}");
            assert_eq!(parse(&fixture), Err(SpecError::BadCode), "flags {flags}");
        }
    }

    #[test]
    fn refuses_an_own_input_with_an_amount_display() {
        let mut fixture = with_pool();
        fixture.own_inputs.inputs.first_mut().unwrap().display =
            crate::wire::Checked::new(crate::Display::Amount { mint: ValueRef::Input(Index::new(2)) });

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

    /// The kind and the source of an own input are client hints. `publish` takes them as opaque
    /// bytes, and every reader that parses refuses a bad one.
    #[test]
    fn publish_accepts_a_bad_own_input_hint_that_every_reader_refuses() {
        let mut fixture = with_pool();
        let kind = fixture.text(b"Not A Kind");
        fixture.own_inputs.kinds = vec![ImplementationInputKindV1 { input: Index::new(0), kind }];

        assert_eq!(publish(&fixture), Ok(()));
        assert_eq!(parse(&fixture), Err(SpecError::BadIndex));
    }

    #[test]
    fn refuses_a_source_that_is_not_a_bound_read() {
        let mut fixture = with_pool();
        let output = fixture.own_inputs.inputs.first().unwrap().name;
        fixture.own_inputs.sources =
            vec![ImplementationSourcedInputV1 { input: Index::new(0), read: Index::new(1), output }];
        assert_eq!(parse(&fixture), Err(SpecError::BadIndex));
    }

    #[test]
    fn a_bound_input_is_an_input_or_a_literal() {
        let mut fixture = with_pool();
        let entry = fixture.own_inputs.read_inputs.first_mut().unwrap();
        entry.value = ValueRef::ImplementationInput(Index::new(0)).into();
        assert_eq!(parse(&fixture), Ok(()));

        let entry = fixture.own_inputs.read_inputs.first_mut().unwrap();
        entry.value = ValueRef::Account(Index::new(0)).into();
        assert_eq!(parse(&fixture), Err(SpecError::BadIndex));

        let entry = fixture.own_inputs.read_inputs.first_mut().unwrap();
        entry.value = ValueRef::Input(Index::new(0)).into();
        fixture.own_inputs.read_bindings.first_mut().unwrap().inputs = Range::new(0, 2);
        assert_eq!(parse(&fixture), Err(SpecError::OutOfBounds));
    }

    #[test]
    fn refuses_two_own_inputs_of_one_name() {
        let mut fixture = with_pool();
        fixture.message = fixture.text(b"transfer {i3} lamports from {i0} to {i1} in pool {x0} and {x1}");
        let pool = *fixture.own_inputs.inputs.first().unwrap();
        fixture.own_inputs.inputs.push(pool);

        assert_eq!(parse(&fixture), Err(SpecError::BadCode));
    }

    fn name() -> impl Strategy<Value = String> {
        "[a-z][a-zA-Z0-9]{0,7}"
    }

    proptest! {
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
                let bindings = implementation.read_bindings();
                prop_assert!(bindings.is_ok_and(|bindings| bindings.iter().all(|binding| implementation.read_inputs(binding).is_ok())));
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

                    InputV1 { name, value_type: crate::wire::Checked::new(ValueType::try_from(*value_type).unwrap()), flags: InputFlags::OPTIONAL, ..InputV1::default() }
                })
                .collect();

            let bytes = fixture.build();
            let implementation = Implementation::parse(&bytes).unwrap();
            let read: Vec<(String, u8)> = implementation
                .implementation_inputs()
                .unwrap()
                .iter()
                .map(|input| (String::from_utf8(implementation.text(input.name).unwrap().to_vec()).unwrap(), u8::from(input.value_type().unwrap())))
                .collect();

            prop_assert_eq!(read, written);
        }
    }
}
