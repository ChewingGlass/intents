//! What an implementation reports after its transaction lands (`DESIGN.md`, 4.1 and 4.19): the
//! layouts of the events that its programs emit, a binding for each landed output of the interface,
//! and a flow's named outcomes.
//!
//! An event layout is a borsh layout of scalar fields, each of a type in the event types table. A
//! binding names a field by its name.

use bytemuck::{Pod, Zeroable};

use super::view::Implementation;
use crate::code::wire_code;
use crate::counts::check_index;
use crate::{BaseType, PodU16, PoolRefV1, RangeV1, SpecError, ValueRef, ValueRefV1, ValueSource};

/// Joins the fields of a binding whose values add up, such as `available+disinvested`.
pub const PATH_SEPARATOR: u8 = b'+';

/// An implementation's event types and fields.
#[derive(Clone, Copy)]
pub struct EventLayout<'a> {
    implementation: Implementation<'a>,
    types: &'a [EventTypeV1],
    fields: &'a [EventFieldV1],
}

/// An Anchor event: `discriminator` then the fields in borsh. `program` is an address or an input,
/// and only an event that this program printed or emitted counts.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct EventV1 {
    pub name: PoolRefV1,
    pub program: ValueRefV1,
    pub discriminator: [u8; 8],
    /// A range of the event fields table.
    pub fields: RangeV1,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct EventFieldV1 {
    pub name: PoolRefV1,
    /// An index of the event types table.
    pub field_type: u8,
}

/// `payload[0]` is the field's `BaseType`. The other bytes are zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct EventTypeV1 {
    pub kind: u8,
    pub payload: [u8; 3],
}

/// A landed output of the interface, by index, and where its value comes from. `payload` holds the
/// source's data, laid out as `LandedSource` reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct LandedV1 {
    pub output: u8,
    pub kind: u8,
    pub payload: [u8; 6],
}

/// An outcome matches an event whose field at `path` holds `value`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct EventFilterV1 {
    pub path: PoolRefV1,
    pub value: ValueRefV1,
}

/// A terminal outcome of a flow, such as `fulfilled`. An event that a transaction after the flow's
/// last landed step emitted, and whose fields match `filters`, ends the flow with this outcome.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct OutcomeV1 {
    pub name: PoolRefV1,
    pub event: u8,
    /// A range of the event filters table. At least one filter names an address field.
    pub filters: RangeV1,
    pub message: PoolRefV1,
    /// A range of the outcome outputs table, whose bindings read the outcome's event.
    pub outputs: RangeV1,
}

wire_code! {
    pub enum EventTypeKind {
        /// An integer, a bool, an address, a string, or bytes.
        Scalar = 1,
    }
}

wire_code! {
    pub enum LandedKind {
        /// The fields that `path` joins with `+`, added up over every event that matches.
        Sum = 1,
        /// How much a token balance grew, from the transaction's balances before and after.
        Increase = 2,
        /// How much a token balance shrank.
        Decrease = 3,
    }
}

/// A decoded `LandedV1` payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandedSource {
    Sum { event: u8, path: PoolRefV1 },
    Increase { owner: ValueRef, mint: ValueRef },
    Decrease { owner: ValueRef, mint: ValueRef },
}

impl EventTypeV1 {
    pub fn new(base: BaseType) -> Self {
        Self { kind: EventTypeKind::Scalar.into(), payload: [base.into(), 0, 0] }
    }

    pub fn decode(&self) -> Result<BaseType, SpecError> {
        match (EventTypeKind::try_from(self.kind)?, self.payload) {
            (EventTypeKind::Scalar, [base, 0, 0]) => scalar(BaseType::try_from(base)?),
            (EventTypeKind::Scalar, _) => Err(SpecError::BadCode),
        }
    }
}

/// An event field holds an integer, a bool, an address, a string, or bytes. A mint is an address.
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

impl LandedV1 {
    pub fn new(output: u8, source: LandedSource) -> Self {
        let event_payload = |event: u8, path: PoolRefV1| {
            let (PodU16([offset_low, offset_high]), PodU16([len_low, len_high])) = (path.offset, path.len);

            [event, offset_low, offset_high, len_low, len_high, 0]
        };
        let balance_payload = |owner: ValueRef, mint: ValueRef| {
            let ([owner_source, owner_index], [mint_source, mint_index]) = (owner.to_bytes(), mint.to_bytes());

            [owner_source, owner_index, mint_source, mint_index, 0, 0]
        };
        let (kind, payload) = match source {
            LandedSource::Sum { event, path } => (LandedKind::Sum, event_payload(event, path)),
            LandedSource::Increase { owner, mint } => (LandedKind::Increase, balance_payload(owner, mint)),
            LandedSource::Decrease { owner, mint } => (LandedKind::Decrease, balance_payload(owner, mint)),
        };

        Self { output, kind: kind.into(), payload }
    }

    pub fn source(&self) -> Result<LandedSource, SpecError> {
        let [first, second, third, fourth, fifth, sixth] = self.payload;
        let path = PoolRefV1 { offset: PodU16([second, third]), len: PodU16([fourth, fifth]) };
        let owner = ValueRef::from_bytes([first, second]);
        let mint = ValueRef::from_bytes([third, fourth]);
        let unused = |bytes: &[u8]| match bytes.iter().all(|byte| *byte == 0) {
            true => Ok(()),
            false => Err(SpecError::BadCode),
        };

        match LandedKind::try_from(self.kind)? {
            LandedKind::Sum => unused(&[sixth]).map(|()| LandedSource::Sum { event: first, path }),
            LandedKind::Increase => {
                unused(&[fifth, sixth])?;
                Ok(LandedSource::Increase { owner: owner?, mint: mint? })
            }
            LandedKind::Decrease => {
                unused(&[fifth, sixth])?;
                Ok(LandedSource::Decrease { owner: owner?, mint: mint? })
            }
        }
    }
}

impl<'a> EventLayout<'a> {
    pub fn event_type(&self, index: u8) -> Result<BaseType, SpecError> {
        self.types.get(usize::from(index)).ok_or(SpecError::BadIndex)?.decode()
    }

    pub fn fields(&self, fields: RangeV1) -> Result<&'a [EventFieldV1], SpecError> {
        self.fields.get(fields.within(self.fields.len())?).ok_or(SpecError::OutOfBounds)
    }

    pub fn field_name(&self, field: &EventFieldV1) -> Result<&'a [u8], SpecError> {
        self.implementation.text(field.name)
    }

    /// The field that `name` names among `fields`, and its position among them.
    pub fn field(&self, fields: RangeV1, name: &[u8]) -> Result<(usize, &'a EventFieldV1), SpecError> {
        let fields = self.fields(fields)?;
        let mut named = fields.iter().enumerate().filter(|(_, field)| self.field_name(field).ok() == Some(name));

        named.next().ok_or(SpecError::BadIndex)
    }

    /// The type of the field that `name` names among `fields`.
    pub fn field_type(&self, fields: RangeV1, name: &[u8]) -> Result<BaseType, SpecError> {
        self.event_type(self.field(fields, name)?.1.field_type)
    }
}

impl<'a> Implementation<'a> {
    pub fn events(&self) -> Result<&'a [EventV1], SpecError> {
        self.table(self.fixed().events)
    }

    pub fn event_layout(&self) -> Result<EventLayout<'a>, SpecError> {
        Ok(EventLayout {
            implementation: *self,
            types: self.table(self.fixed().event_types)?,
            fields: self.table(self.fixed().event_fields)?,
        })
    }

    /// One binding for each landed output that the implementation reports.
    pub fn landed(&self) -> Result<&'a [LandedV1], SpecError> {
        self.table(self.fixed().landed)
    }

    pub fn event_filters(&self, filters: RangeV1) -> Result<&'a [EventFilterV1], SpecError> {
        let table: &'a [EventFilterV1] = self.table(self.fixed().event_filters)?;

        table.get(filters.within(table.len())?).ok_or(SpecError::OutOfBounds)
    }

    pub fn outcomes(&self) -> Result<&'a [OutcomeV1], SpecError> {
        self.table(self.fixed().outcomes)
    }

    /// The landed outputs that the outcome gives, from its event.
    pub fn outcome_outputs(&self, outcome: &OutcomeV1) -> Result<&'a [LandedV1], SpecError> {
        let table: &'a [LandedV1] = self.table(self.fixed().outcome_outputs)?;

        table.get(outcome.outputs.within(table.len())?).ok_or(SpecError::OutOfBounds)
    }

    /// The message of an outcome, which can name the payers, its event's fields, and its landed
    /// outputs.
    pub fn outcome_message(&self, outcome: &OutcomeV1) -> Result<crate::template::Template<'a>, SpecError> {
        let message = self.text(outcome.message)?;

        Ok(crate::template::Template::unchecked(message, crate::template::TemplateScope::OUTCOME))
    }

    /// The type of the field that `name` names among `fields`.
    pub fn event_field_type(&self, fields: RangeV1, name: &[u8]) -> Result<BaseType, SpecError> {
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

        let program = ValueRef::try_from(event.program)?;

        match program.source {
            ValueSource::Address => check_index(program.index, self.addresses()?.len()),
            ValueSource::Input => Ok(()),
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Literal
            | ValueSource::Bumps
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::ImplementationInput
            | ValueSource::StatedBuild => Err(SpecError::BadIndex),
        }
    }

    fn check_landed(&self, binding: &LandedV1) -> Result<(), SpecError> {
        let events = self.events()?;
        let event = |index: u8| events.get(usize::from(index)).ok_or(SpecError::BadIndex);

        match binding.source()? {
            LandedSource::Sum { event: index, path } => self.check_paths(event(index)?, self.text(path)?),
            LandedSource::Increase { owner, mint } | LandedSource::Decrease { owner, mint } => {
                [owner, mint].into_iter().try_for_each(|value| self.check_balance_value(value))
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

    /// A balance names an input, an output, or an address of the implementation.
    fn check_balance_value(&self, value: ValueRef) -> Result<(), SpecError> {
        match value.source {
            ValueSource::Input | ValueSource::Output => Ok(()),
            ValueSource::Address => check_index(value.index, self.addresses()?.len()),
            ValueSource::None
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Literal
            | ValueSource::Bumps
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::ImplementationInput
            | ValueSource::StatedBuild => Err(SpecError::BadIndex),
        }
    }

    /// An outcome names an event that exists, filters at least one address field of it with a flow
    /// value, and binds each landed output at most once, from its own event.
    pub(super) fn check_outcome(&self, outcome: &OutcomeV1, literals: usize) -> Result<(), SpecError> {
        self.text(outcome.name)?;
        self.outcome_message(outcome)?.parts().try_for_each(|part| part.map(|_| ()))?;

        let fields = self.events()?.get(usize::from(outcome.event)).ok_or(SpecError::BadIndex)?.fields;
        let addresses = self.event_filters(outcome.filters)?.iter().try_fold(0usize, |addresses, filter| {
            super::flow::check_step_value(ValueRef::try_from(filter.value)?, literals)?;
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
        assert_eq!(size_of::<EventTypeV1>(), 4);
        assert_eq!(size_of::<LandedV1>(), 8);
        assert_eq!(size_of::<EventFilterV1>(), 6);
        assert_eq!(size_of::<OutcomeV1>(), 13);
    }

    #[test]
    fn an_event_type_decodes_back() {
        assert_eq!(EventTypeV1::new(BaseType::U64).decode(), Ok(BaseType::U64));
        assert_eq!(EventTypeV1::new(BaseType::Mint).decode(), Err(SpecError::BadCode));
        assert_eq!(
            EventTypeV1 { payload: [BaseType::U64.into(), 1, 0], ..EventTypeV1::new(BaseType::U64) }.decode(),
            Err(SpecError::BadCode)
        );
    }

    #[test]
    fn a_landed_source_decodes_back() {
        let path = PoolRefV1 { offset: PodU16::new(513), len: PodU16::new(14) };
        let owner = ValueRef { source: ValueSource::Input, index: 0 };
        let mint = ValueRef { source: ValueSource::Output, index: 1 };
        let sources = [
            LandedSource::Sum { event: 0, path },
            LandedSource::Increase { owner, mint },
            LandedSource::Decrease { owner, mint },
        ];

        sources.into_iter().for_each(|source| assert_eq!(LandedV1::new(3, source).source(), Ok(source)));
    }

    #[test]
    fn landed_and_event_type_codes_are_pinned() {
        let landed = [LandedKind::Sum, LandedKind::Increase, LandedKind::Decrease].map(u8::from);

        assert_eq!(landed, [1, 2, 3]);
        assert_eq!(u8::from(EventTypeKind::Scalar), 1);
    }
}
