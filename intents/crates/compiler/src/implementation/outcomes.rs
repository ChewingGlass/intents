//! A flow's outcomes (`DESIGN.md`, 4.19). An outcome names an event and filters on its fields. The
//! flow ends with the first outcome whose event a transaction after the flow's last landed step
//! emitted, and reports the outcome's landed outputs. An outcome output is a landed binding, which
//! reads the outcome's own event.

use sdp_intents_spec::wire::{EventFilterV1, OutcomeV1, RangeV1};
use sdp_intents_spec::{BaseType, LandedSource};

use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::reader::Node;
use crate::scope::{Allowed, Names};
use crate::template::compile_template;

/// The event of an outcome, and the range of its filters.
struct OutcomeEvent {
    event: u8,
    filters: RangeV1,
}

impl Build<'_, '_> {
    /// `{ "<name>": { "event": …, "message"?: …, "outputs"?: { "<landed output>": <binding> } } }`.
    pub(super) fn read_outcomes(&mut self, node: &Node<'_>) {
        let Some(mut object) = node.object(self.sink) else { return };
        let names: Vec<String> = node.value.as_object().map(|map| map.keys().cloned().collect()).unwrap_or_default();

        for name in names {
            let Some(outcome) = object.field(&name) else { continue };

            if let Some(entry) = self.read_outcome(&name, &outcome) {
                self.outcomes.push(entry);
            }
        }

        object.finish(self.sink);
    }

    /// The message can name the event's fields and the landed outputs that the outcome gives.
    fn read_outcome(&mut self, name: &str, node: &Node<'_>) -> Option<OutcomeV1> {
        let mut object = node.object(self.sink)?;
        let event = object.required("event", self.sink).and_then(|event| self.read_outcome_event(&event));
        let outputs = object.field("outputs");
        let bound: Vec<String> = outputs
            .as_ref()
            .and_then(|outputs| outputs.value.as_object())
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default();
        let message = object.field("message").and_then(|message| {
            let names = Names {
                event: event.as_ref().and_then(|read| self.events.get(usize::from(read.event))),
                landed: &bound,
                ..Names::new(self.schema, &[], Allowed { payers: true, accounts: false, builder: false })
            };

            compile_template(&message, &names, self.sink)
        });
        object.finish(self.sink);

        let OutcomeEvent { event, filters } = event?;
        let first = self.outcome_outputs.len();

        if let Some(outputs) = outputs {
            self.read_outcome_outputs(&outputs, event)?;
        }

        Some(OutcomeV1 {
            name: self.pool.add(name.as_bytes()),
            event,
            filters,
            message: self.pool.add(&message.unwrap_or_default()),
            outputs: self.range(first, self.outcome_outputs.len(), "outcome outputs")?,
        })
    }

    fn read_outcome_outputs(&mut self, node: &Node<'_>, event: u8) -> Option<()> {
        let mut object = node.object(self.sink)?;
        let names: Vec<String> = node.value.as_object().map(|map| map.keys().cloned().collect()).unwrap_or_default();
        let mut read = Some(());

        for name in names {
            let Some(value) = object.field(&name) else { continue };
            let binding =
                self.read_landed_binding(&name, &value).filter(|binding| self.reads_event(binding, event, &value));
            read = read.and(binding.map(|binding| self.outcome_outputs.push(binding)));
        }

        object.finish(self.sink);
        read
    }

    /// Only the outcome's event is known when the flow ends, so an output reads that event.
    fn reads_event(&mut self, binding: &sdp_intents_spec::wire::LandedV1, event: u8, node: &Node<'_>) -> bool {
        let read = match binding.source() {
            Ok(
                LandedSource::Field { event: read, .. }
                | LandedSource::Sum { event: read, .. }
                | LandedSource::Count { event: read },
            ) => Some(read),
            Ok(LandedSource::Increase { .. } | LandedSource::Decrease { .. }) | Err(_) => None,
        };

        if read != Some(event) {
            let name = self.events.get(usize::from(event)).map(|layout| layout.name.clone()).unwrap_or_default();
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                format!("an outcome's output reads a field of its event `{name}`"),
            ));
        }

        read == Some(event)
    }

    /// `{ "name": "<Name>", "where": { "<path>": <value>, … } }`. The filters name at least one
    /// address field, which the service searches the transaction history of.
    fn read_outcome_event(&mut self, body: &Node<'_>) -> Option<OutcomeEvent> {
        let mut object = body.object(self.sink)?;
        let event = object.required("name", self.sink).and_then(|name| self.read_event_name(&name));
        let filters = object.required("where", self.sink);
        let pointer = object.pointer().to_owned();
        object.finish(self.sink);

        let event = event?;
        let first = self.event_filters.len();
        let addresses = self.read_filters(&filters?, event)?;

        if addresses == 0 {
            self.sink.push(
                Diagnostic::new(Code::MissingKey, &format!("{pointer}/where"), "an outcome filters an address field")
                    .help("the service finds the event through the transaction history of that address"),
            );
            return None;
        }

        let filters = self.range(first, self.event_filters.len(), "event filters")?;

        Some(OutcomeEvent { event, filters })
    }

    /// Each filter, and how many of them name an address field.
    fn read_filters(&mut self, node: &Node<'_>, event: u8) -> Option<usize> {
        let mut object = node.object(self.sink)?;
        let paths: Vec<String> = node.value.as_object().map(|map| map.keys().cloned().collect()).unwrap_or_default();
        let mut addresses = Some(0usize);

        for path in paths {
            let Some(value) = object.field(&path) else { continue };
            let filter = self.read_filter(&path, &value, event);

            addresses = match (addresses, filter) {
                (Some(count), Some((filter, base))) => {
                    self.event_filters.push(filter);
                    Some(count.saturating_add(usize::from(base == BaseType::Address)))
                }
                _ => None,
            };
        }

        object.finish(self.sink);
        addresses
    }

    fn read_filter(&mut self, path: &str, node: &Node<'_>, event: u8) -> Option<(EventFilterV1, BaseType)> {
        let base = match self.events.get(usize::from(event))?.path_type(path) {
            Ok(base) => base,
            Err(reason) => {
                self.sink.push(Diagnostic::new(Code::UnknownReference, &node.pointer, reason));
                return None;
            }
        };
        let text = node.str(self.sink)?;
        let resolved = self.resolve_flow_reference(node, text)?;
        let given = resolved.shape.value_type;
        let fits =
            !given.array && (given.base == base || (base == BaseType::Address && super::flow::is_address(given.base)));

        if !fits {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                format!(
                    "`{text}` is a `{}`, and the field `{path}` is a `{}`",
                    crate::value_type::name(given.base),
                    crate::value_type::name(base)
                ),
            ));
            return None;
        }

        Some((EventFilterV1 { path: self.pool.add(path.as_bytes()), value: resolved.value }, base))
    }
}
