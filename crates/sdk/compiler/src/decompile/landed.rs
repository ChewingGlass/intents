//! An implementation's event layouts and landed bindings, as `implementation/landed.rs` reads them.

use intents_spec::layout::EventFields;
use intents_spec::wire::{EventFieldV1, EventV1, LandedV1};
use intents_spec::{EventLayout, LandedSource, Range, ValueRef, PATH_SEPARATOR};
use serde_json::{Map, Value};

use super::implementation::Document;
use super::json::{object, sparse_object, utf8};
use super::DecompileError;
use crate::event_layout::discriminator;

impl Document<'_, '_> {
    /// `{ "<Name>": { "program": …, "fields": [ … ] } }`, or `None` with no events.
    pub(super) fn events(&self) -> Result<Option<Value>, DecompileError> {
        let events: Map<String, Value> =
            self.view.events()?.iter().map(|event| self.event(event)).collect::<Result<_, _>>()?;

        Ok((!events.is_empty()).then_some(Value::Object(events)))
    }

    fn event(&self, event: &EventV1) -> Result<(String, Value), DecompileError> {
        let name = utf8(self.view.text(event.name)?)?.to_owned();
        let program = event.program.get()?;
        let program = match program {
            ValueRef::ImplementationAddress(address) => self.names.address(address)?,
            ValueRef::None(_)
            | ValueRef::Address(_)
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
            | ValueRef::StatedBuild(_) => self.names.reference(program)?,
        };
        if event.discriminator != discriminator(&name) {
            return Err(DecompileError::Unrepresentable("an event whose discriminator is not Anchor's"));
        }

        let entry = object([
            ("program", Value::from(program)),
            ("fields", self.fields(&self.view.event_layout()?, event.fields)?),
        ]);

        Ok((name, entry))
    }

    /// `[["name", <type>], …]`.
    fn fields(&self, layout: &EventLayout<'_>, fields: Range<EventFields>) -> Result<Value, DecompileError> {
        let fields: Vec<Value> = layout
            .fields(fields)?
            .iter()
            .map(|field: &EventFieldV1| {
                let name = utf8(layout.field_name(field)?)?;

                let base = layout.event_type(field.field_type)?;

                Ok(Value::Array(vec![Value::from(name), Value::from(crate::value_type::name(base))]))
            })
            .collect::<Result<_, DecompileError>>()?;

        Ok(Value::Array(fields))
    }

    /// `{ "<landed output>": <binding> }`, or `None` with no bindings.
    pub(super) fn landed(&self) -> Result<Option<Value>, DecompileError> {
        let bindings = self.bindings(self.view.landed()?)?;

        Ok((!bindings.is_empty()).then_some(Value::Object(bindings)))
    }

    /// `{ "<landed output>": <binding> }`, of a landed table or of an outcome's outputs.
    pub(super) fn bindings(&self, bindings: &[LandedV1]) -> Result<Map<String, Value>, DecompileError> {
        bindings
            .iter()
            .map(|binding| {
                let name = self
                    .names
                    .landed
                    .get(usize::from(binding.output))
                    .ok_or(DecompileError::Spec(intents_spec::SpecError::BadIndex))?;

                Ok((name.clone(), self.binding(binding.source()?)?))
            })
            .collect()
    }

    fn binding(&self, source: LandedSource) -> Result<Value, DecompileError> {
        let delta = |owner: ValueRef, mint: ValueRef, direction: Option<&str>| -> Result<Value, DecompileError> {
            Ok(object([(
                "delta",
                sparse_object([
                    ("owner", Some(Value::from(self.names.value(owner)?))),
                    ("mint", Some(Value::from(self.names.value(mint)?))),
                    ("direction", direction.map(Value::from)),
                ]),
            )]))
        };

        match source {
            LandedSource::Sum { event, path } => self.event_binding(event, path),
            LandedSource::Increase { owner, mint, .. } => delta(owner, mint, None),
            LandedSource::Decrease { owner, mint, .. } => delta(owner, mint, Some("decrease")),
        }
    }

    /// `{ "event": …, "field": … }`. Fields that add up are a list.
    fn event_binding(
        &self,
        event: intents_spec::Index<intents_spec::layout::Events>,
        path: intents_spec::wire::Text,
    ) -> Result<Value, DecompileError> {
        let text = utf8(self.view.text(path)?)?;
        let paths: Vec<&str> = text.split(char::from(PATH_SEPARATOR)).collect();
        let field = match paths.as_slice() {
            [one] => Value::from(*one),
            _ => Value::from(paths),
        };

        Ok(object([("event", Value::from(self.event_name(event)?)), ("field", field)]))
    }

    pub(super) fn event_name(
        &self,
        event: intents_spec::Index<intents_spec::layout::Events>,
    ) -> Result<&str, DecompileError> {
        let event = self
            .view
            .events()?
            .get(usize::from(event))
            .ok_or(DecompileError::Spec(intents_spec::SpecError::BadIndex))?;

        utf8(self.view.text(event.name)?)
    }
}
