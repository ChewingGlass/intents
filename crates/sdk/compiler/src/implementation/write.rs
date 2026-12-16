use intents_spec::wire::Builder;
use intents_spec::wire::DocumentIdV1;
use intents_spec::ImplementationDoc;

use intents_spec::{
    check_flow_guarantees, FlowDocuments, GuaranteeError, Implementation, Interface, RecipeKind, SpecError,
    StepDocuments, Text,
};

use super::recipe::Recipe;
use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::envelope::Envelope;
use crate::event_layout::EventTables;
use crate::limits;
use crate::resolve::InterfaceMatch;
use crate::writer::Overflow;

/// The fixed part's values that are not tables.
struct Header {
    id: DocumentIdV1,
    implements: DocumentIdV1,
    cluster: intents_spec::Address,
    name: Text,
    message: Text,
    url: Text,
}

impl Build<'_, '_> {
    pub(super) fn write(
        &mut self,
        envelope: &Envelope,
        implements: &InterfaceMatch<'_>,
        message: &[u8],
        recipe: Recipe,
        cluster: intents_spec::Address,
    ) -> Option<Vec<u8>> {
        let name = self.pool.add(envelope.id.name.as_bytes());
        let message = self.pool.add(message);
        let url = self.pool.add(&recipe.url);
        let events = self.event_tables();
        limits::check(self.sink, "", "bytes in the pool", self.pool.len(), limits::POOL_BYTES);

        let interface = implements.interface.document_id;
        let header = Header {
            id: envelope.document_id,
            implements: DocumentIdV1 { version: implements.lowest, ..interface },
            cluster,
            name,
            message,
            url,
        };
        let bytes = crate::limits::written(self.build(&header, &recipe, &events), self.sink)?;
        limits::check(self.sink, "", "bytes in the document", bytes.len(), limits::DOCUMENT_BYTES);

        self.check_document(&bytes, recipe.kind, implements);

        self.sink.is_empty().then_some(bytes)
    }

    fn build(&self, header: &Header, recipe: &Recipe, events: &EventTables) -> Result<Vec<u8>, Overflow> {
        let builder = Builder::<ImplementationDoc> {
            id: header.id,
            implements: header.implements,
            cluster: header.cluster,
            recipe_kind: recipe.kind.into(),
            name: header.name,
            message: header.message,
            url: header.url,
            applies_checks: &self.applies,
            applies_messages: self.applies_messages(),
            implementation_post_conditions: &self.post_conditions,
            implementation_addresses: self.addresses.entries()?,
            accounts: &self.accounts,
            seeds: &self.seeds,
            instructions: &self.instructions,
            instruction_accounts: &self.instruction_accounts,
            segments: &self.segments,
            output_bindings: &self.output_bindings,
            implementation_literals: &self.literals,
            names: &self.names,
            events: &events.events,
            event_fields: &events.fields,
            event_types: &events.types,
            landed: &self.landed,
            event_filters: &self.event_filters,
            outcomes: &self.outcomes,
            outcome_outputs: &self.outcome_outputs,
            compute_nodes: &self.compute_nodes,
            computed_outputs: &self.computed_outputs,
            read_bindings: &self.read_bindings,
            funder_slots: &self.funder_slots,
            account_kinds: &self.account_kinds,
            authorities: &self.authorities,
            stated_signers: self.stated_signers.unwrap_or_default(),
            implementation_inputs: &self.own_inputs,
            implementation_input_kinds: &self.own_input_kinds,
            implementation_input_sources: &self.own_input_sources,
            implementation_read_inputs: &self.read_inputs,
            steps: &self.steps,
            step_inputs: &self.step_inputs,
            flow_max_tier: self.flow_tier,
            shielded: recipe.shielded.unwrap_or_default(),
            pool: self.pool.bytes()?,
        };

        builder.build()
    }

    fn check_document(&mut self, bytes: &[u8], kind: RecipeKind, implements: &InterfaceMatch<'_>) {
        match Implementation::parse(bytes) {
            Ok(compiled) => {
                crate::limits::check_spec(intents_spec::limits::check_implementation(&compiled), self.sink);
                crate::limits::check_spec(intents_spec::limits::check_implementation_hints(&compiled), self.sink);

                if kind == RecipeKind::Flow {
                    self.check_flow_guarantees(compiled, implements);
                }
            }

            Err(error) => self.sink.push(Diagnostic::new(
                Code::Internal,
                "",
                format!("the compiled implementation does not parse: {error}"),
            )),
        }
    }

    /// The event layouts, with their names in the pool.
    fn event_tables(&mut self) -> EventTables {
        let mut tables = EventTables::default();

        for event in &self.events {
            if tables.add(event, &mut self.pool).is_none() {
                self.sink.push(Diagnostic::new(
                    Code::LimitExceeded,
                    "/events",
                    "an event layout has more than 255 entries",
                ));
            }
        }

        limits::check(self.sink, "/events", "event fields", tables.fields.len(), limits::EVENT_FIELDS);
        limits::check(self.sink, "/events", "event types", tables.types.len(), limits::EVENT_TYPES);

        tables
    }

    /// A flow's guarantees must follow from its steps', at the versions that the catalog holds.
    /// The service checks the versions that a request pins again before it starts.
    fn check_flow_guarantees(&mut self, flow: Implementation<'_>, implements: &InterfaceMatch<'_>) {
        let Ok(interface) = Interface::parse(&implements.interface.bytes) else { return };
        let flow_documents = FlowDocuments { interface, flow };

        match flow_step_documents(flow, &self.step_documents).map(|steps| check_flow_guarantees(flow_documents, &steps))
        {
            Ok(Ok(())) => {}
            Ok(Err(GuaranteeError::Unproved { condition })) => self.sink.push(
                Diagnostic::new(
                    Code::InvalidValue,
                    "/recipe/steps",
                    format!("the steps do not guarantee `{}`", guarantee_text(flow_documents, condition)),
                )
                .help("each step's guarantees must bound the flow's: their outflows add up to at most the flow's"),
            ),
            Ok(Err(GuaranteeError::Inflow { .. })) => self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                "/postConditions",
                "a flow cannot guarantee an inflow, because a flow that stops after a step has not received it",
            )),
            Ok(Err(error)) => self.sink.push(Diagnostic::new(Code::Internal, "/recipe/steps", format!("{error:?}"))),
            Err(error) => self.sink.push(Diagnostic::new(Code::Internal, "/recipe/steps", error.to_string())),
        }
    }
}

/// Each step's and each recovery's documents, with the inputs that the flow binds to them.
fn flow_step_documents<'a>(
    flow: Implementation<'a>,
    compiled: &'a [super::flow::StepCompiled<'_>],
) -> Result<Vec<StepDocuments<'a>>, SpecError> {
    let mut documents = compiled.iter();
    let mut next = |inputs| {
        let step = documents.next().ok_or(SpecError::BadIndex)?;

        Ok::<_, SpecError>(StepDocuments {
            interface: Interface::parse(&step.interface.bytes)?,
            implementation: Implementation::parse(&step.implementation.bytes)?,
            inputs,
        })
    };

    flow.steps()?.iter().try_fold(Vec::new(), |mut steps, step| {
        steps.push(next(flow.step_inputs(step)?)?);

        if !step.recover.is_empty() {
            steps.push(next(flow.recover_inputs(step)?)?);
        }

        Ok(steps)
    })
}

/// The flow's guarantee at `condition`, for an error that names it, such as `outflow 1`. The interface's
/// postconditions count first.
pub fn guarantee_text(flow: FlowDocuments<'_>, condition: usize) -> String {
    let key = flow
        .guarantee_check(condition)
        .ok()
        .and_then(|kind| crate::post_condition::CHECKS.iter().find(|check| check.kind == kind))
        .map_or("postcondition", |check| check.key);

    format!("{key} {condition}")
}
