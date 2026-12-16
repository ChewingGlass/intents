//! What an implementation reports after its transaction lands (`DESIGN.md`, 4.1 and 4.19): the
//! layouts of the events that its programs emit, a binding for each landed output of the interface,
//! and a flow's named outcomes.
//!
//! An event layout is a borsh layout of scalar fields, each of a type in the event types table. A
//! binding names a field by its name.

use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

#[cfg(not(target_os = "solana"))]
use super::view::Implementation;
use crate::layout::{
    Checked, EventFields, EventFilters, EventTypes, Events, Index, LandedOutputs, OutcomeOutputs, Range,
};
use crate::layout::{Zero, Zero1};
#[cfg(not(target_os = "solana"))]
use crate::{counts::check_index, Place, SpecError};
use crate::{BaseType, Text, ValueRef};

/// Joins the fields of a binding whose values add up, such as `available+disinvested`.
pub const PATH_SEPARATOR: u8 = b'+';

/// An implementation's event types and fields.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy)]
pub struct EventLayout<'a> {
    implementation: Implementation<'a>,
    types: &'a [EventTypeV1],
    fields: &'a [EventFieldV1],
}

/// An event field, and the fields that the event holds before it.
#[cfg(not(target_os = "solana"))]
#[derive(Clone, Copy)]
pub struct LocatedField<'a> {
    pub preceding: &'a [EventFieldV1],
    pub field: &'a EventFieldV1,
}

/// An Anchor event: `discriminator` then the fields in borsh. `program` is an address or an input,
/// and only an event that this program printed or emitted counts.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct EventV1 {
    pub name: Text,
    pub program: crate::layout::Checked<ValueRef, 2>,
    pub discriminator: [u8; 8],
    pub fields: Range<EventFields>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct EventFieldV1 {
    pub name: Text,
    pub field_type: Index<EventTypes>,
}

/// The type of an event field. A new kind of type is a new variant.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum EventType {
    /// An integer, a bool, an address, a string, or bytes.
    Scalar(BaseType) = 1,
}

const _: () = assert!(core::mem::size_of::<EventType>() == 2);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct EventTypeV1 {
    pub event_type: Checked<EventType, 2>,
}

/// Where the value of a landed output comes from. A new source is a new variant.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum LandedSource {
    /// The fields that `path` joins with `+`, added up over every event that matches.
    Sum { event: Index<Events>, path: Text } = 1,
    /// How much a token balance grew, from the transaction's balances before and after.
    Increase { owner: ValueRef, mint: ValueRef, zero: Zero1 } = 2,
    /// How much a token balance shrank.
    Decrease { owner: ValueRef, mint: ValueRef, zero: Zero1 } = 3,
}

const _: () = assert!(core::mem::size_of::<LandedSource>() == 6);

/// A landed output of the interface, and where its value comes from.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct LandedV1 {
    pub output: Index<LandedOutputs>,
    pub source: Checked<LandedSource, 6>,
}

/// An outcome matches an event whose field at `path` holds `value`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct EventFilterV1 {
    pub path: Text,
    pub value: crate::layout::Checked<ValueRef, 2>,
}

/// A terminal outcome of a flow, such as `fulfilled`. An event that a transaction after the flow's
/// last landed step emitted, and whose fields match `filters`, ends the flow with this outcome.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct OutcomeV1 {
    pub name: Text,
    pub event: Index<Events>,
    /// At least one filter names an address field.
    pub filters: Range<EventFilters>,
    pub message: Text,
    /// The bindings that read the outcome's event.
    pub outputs: Range<OutcomeOutputs>,
}

impl LandedSource {
    pub const fn increase(owner: ValueRef, mint: ValueRef) -> Self {
        Self::Increase { owner, mint, zero: Zero1(Zero::Zero) }
    }

    pub const fn decrease(owner: ValueRef, mint: ValueRef) -> Self {
        Self::Decrease { owner, mint, zero: Zero1(Zero::Zero) }
    }
}

#[cfg(not(target_os = "solana"))]
impl EventTypeV1 {
    pub fn new(base: BaseType) -> Self {
        Self { event_type: Checked::new(EventType::Scalar(base)) }
    }

    pub fn decode(&self) -> Result<BaseType, SpecError> {
        match self.event_type.get()? {
            EventType::Scalar(base) => scalar(base),
        }
    }
}

/// An event field holds an integer, a bool, an address, a string, or bytes. A mint is an address.
#[cfg(not(target_os = "solana"))]
fn scalar(base: BaseType) -> Result<BaseType, SpecError> {
    match base {
        BaseType::Mint | BaseType::Intent | BaseType::StatedIntent => Err(SpecError::BadCode),
        base @ BaseType::U8
        | base @ BaseType::U16
        | base @ BaseType::U32
        | base @ BaseType::U64
        | base @ BaseType::U128
        | base @ BaseType::I8
        | base @ BaseType::I16
        | base @ BaseType::I32
        | base @ BaseType::I64
        | base @ BaseType::I128
        | base @ BaseType::Bool
        | base @ BaseType::Address
        | base @ BaseType::String
        | base @ BaseType::Bytes => Ok(base),
    }
}

#[cfg(not(target_os = "solana"))]
impl LandedV1 {
    pub fn new(output: Index<LandedOutputs>, source: LandedSource) -> Self {
        Self { output, source: Checked::new(source) }
    }

    pub fn source(&self) -> Result<LandedSource, SpecError> {
        self.source.get()
    }
}

#[cfg(not(target_os = "solana"))]
impl<'a> EventLayout<'a> {
    pub fn event_type(&self, index: Index<EventTypes>) -> Result<BaseType, SpecError> {
        self.types.get(usize::from(index)).ok_or(SpecError::BadIndex)?.decode()
    }

    pub fn fields(&self, fields: Range<EventFields>) -> Result<&'a [EventFieldV1], SpecError> {
        self.fields.get(fields.within(self.fields.len())?).ok_or(SpecError::OutOfBounds)
    }

    pub fn field_name(&self, field: &EventFieldV1) -> Result<&'a [u8], SpecError> {
        self.implementation.text(field.name)
    }

    /// The field that `name` names among `fields`, and the fields before it.
    pub fn located_field(&self, fields: Range<EventFields>, name: &[u8]) -> Result<LocatedField<'a>, SpecError> {
        let fields = self.fields(fields)?;
        let position = fields.iter().position(|field| self.field_name(field).ok() == Some(name));
        let (preceding, rest) =
            fields.split_at_checked(position.ok_or(SpecError::BadIndex)?).ok_or(SpecError::BadIndex)?;
        let field = rest.first().ok_or(SpecError::BadIndex)?;

        Ok(LocatedField { preceding, field })
    }

    /// The type of the field that `name` names among `fields`.
    pub fn field_type(&self, fields: Range<EventFields>, name: &[u8]) -> Result<BaseType, SpecError> {
        self.event_type(self.located_field(fields, name)?.field.field_type)
    }
}

#[cfg(not(target_os = "solana"))]
impl<'a> Implementation<'a> {
    pub fn event_layout(&self) -> Result<EventLayout<'a>, SpecError> {
        Ok(EventLayout {
            implementation: *self,
            types: self.table(self.fixed().event_types)?,
            fields: self.table(self.fixed().event_fields)?,
        })
    }

    /// The message of an outcome, which can name the payers, its event's fields, and its landed
    /// outputs.
    pub fn outcome_message(&self, outcome: &OutcomeV1) -> Result<crate::template::Template<'a>, SpecError> {
        let message = self.text(outcome.message)?;

        Ok(crate::template::Template::unchecked(message, crate::template::TemplateScope::OUTCOME))
    }

    /// The type of the field that `name` names among `fields`.
    pub fn event_field_type(&self, fields: Range<EventFields>, name: &[u8]) -> Result<BaseType, SpecError> {
        self.event_layout()?.field_type(fields, name)
    }

    /// Each type is a scalar. Each binding names an event and fields that exist, and each landed
    /// output has one binding at most.
    pub(super) fn validate_landed(&self) -> Result<(), SpecError> {
        let fields: &[EventFieldV1] = self.table(self.fixed().event_fields)?;
        let types: &[EventTypeV1] = self.table(self.fixed().event_types)?;

        let layout = self.event_layout()?;
        fields.iter().try_for_each(|field| self.text(field.name).map(|_| ()))?;
        types.iter().try_for_each(|entry| entry.decode().map(|_| ()))?;
        self.events()?.iter().try_for_each(|event| self.check_event(&layout, event))?;

        let landed = self.landed()?;
        landed.iter().try_for_each(|binding| self.check_landed(binding))?;

        match repeats_output(landed) {
            true => Err(SpecError::BadRecipe),
            false => Ok(()),
        }
    }

    fn check_event(&self, layout: &EventLayout<'a>, event: &EventV1) -> Result<(), SpecError> {
        self.text(event.name)?;
        layout.fields(event.fields)?.iter().try_for_each(|field| check_index(field.field_type, layout.types.len()))?;

        self.check_landed_value(Place::EventProgram, event.program.get()?)
    }

    fn check_landed(&self, binding: &LandedV1) -> Result<(), SpecError> {
        let events = self.events()?;
        let event = |index: Index<Events>| events.get(usize::from(index)).ok_or(SpecError::BadIndex);

        match binding.source()? {
            LandedSource::Sum { event: index, path } => self.check_paths(event(index)?, self.text(path)?),
            LandedSource::Increase { owner, mint, .. } | LandedSource::Decrease { owner, mint, .. } => {
                [owner, mint].into_iter().try_for_each(|value| self.check_landed_value(Place::Balance, value))
            }
        }
    }

    /// The fields add up, so each names an unsigned integer.
    fn check_paths(&self, event: &EventV1, paths: &[u8]) -> Result<(), SpecError> {
        paths.split(|byte| *byte == PATH_SEPARATOR).try_for_each(|path| {
            match self.event_field_type(event.fields, path)?.is_unsigned() {
                true => Ok(()),
                false => Err(SpecError::BadCode),
            }
        })
    }

    /// A value that `place` allows. An address names an entry of the implementation's table.
    fn check_landed_value(&self, place: Place, value: ValueRef) -> Result<(), SpecError> {
        if !place.allows(value) {
            return Err(SpecError::BadIndex);
        }

        match value {
            ValueRef::ImplementationAddress(address) => self.entry(address).map(|_| ()),
            ValueRef::Address(_) => Err(SpecError::BadIndex),
            ValueRef::None(_)
            | ValueRef::Input(_)
            | ValueRef::Output(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::IntentInterface(_)
            | ValueRef::IntentImplementation(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::StatedBuild(_) => Ok(()),
        }
    }

    /// An outcome names an event that exists, filters at least one address field of it with a flow
    /// value, and binds each landed output at most once, from its own event.
    pub(super) fn check_outcome(&self, outcome: &OutcomeV1, literals: usize) -> Result<(), SpecError> {
        self.text(outcome.name)?;
        self.outcome_message(outcome)?.parts().try_for_each(|part| part.map(|_| ()))?;

        let fields = self.entry(outcome.event)?.fields;
        let addresses = self.event_filters(outcome)?.iter().try_fold(0usize, |addresses, filter| {
            super::flow::check_step_value(filter.value.get()?, literals)?;
            let base = self.event_field_type(fields, self.text(filter.path)?)?;

            Ok::<_, SpecError>(addresses.saturating_add(usize::from(base == BaseType::Address)))
        })?;
        let outputs = self.outcome_outputs(outcome)?;

        if addresses == 0 || repeats_output(outputs) {
            return Err(SpecError::BadRecipe);
        }

        outputs.iter().try_for_each(|binding| match binding.source()? {
            LandedSource::Sum { event, .. } if event == outcome.event => self.check_landed(binding),
            LandedSource::Sum { .. } | LandedSource::Increase { .. } | LandedSource::Decrease { .. } => {
                Err(SpecError::BadRecipe)
            }
        })
    }
}

/// Whether two bindings give the same landed output.
#[cfg(not(target_os = "solana"))]
fn repeats_output(bindings: &[LandedV1]) -> bool {
    bindings
        .iter()
        .enumerate()
        .any(|(position, binding)| bindings.iter().take(position).any(|earlier| earlier.output == binding.output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn layouts_are_pinned() {
        assert_eq!(size_of::<EventV1>(), 16);
        assert_eq!(size_of::<EventFieldV1>(), 5);
        assert_eq!(size_of::<EventTypeV1>(), 2);
        assert_eq!(size_of::<LandedV1>(), 7);
        assert_eq!(size_of::<EventFilterV1>(), 6);
        assert_eq!(size_of::<OutcomeV1>(), 13);
    }

    #[test]
    fn an_event_type_decodes_back() {
        assert_eq!(EventTypeV1::new(BaseType::U64).decode(), Ok(BaseType::U64));
        assert_eq!(EventTypeV1::new(BaseType::Mint).decode(), Err(SpecError::BadCode));
        assert_eq!(EventTypeV1 { event_type: Checked::from_bytes([2, 4]) }.decode(), Err(SpecError::BadCode));
    }

    #[test]
    fn a_landed_source_decodes_back() {
        let path = Text::new(513, 14);
        let owner = ValueRef::Input(Index::new(0));
        let mint = ValueRef::Output(Index::new(1));
        let sources = [
            LandedSource::Sum { event: Index::new(0), path },
            LandedSource::increase(owner, mint),
            LandedSource::decrease(owner, mint),
        ];

        sources.into_iter().for_each(|source| assert_eq!(LandedV1::new(Index::new(3), source).source(), Ok(source)));
    }
}
