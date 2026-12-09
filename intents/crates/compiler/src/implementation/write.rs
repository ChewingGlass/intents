use sdp_intents_spec::wire::{
    AppliesMessagesDocV1, ComputeDocV1, DeclarationsDocV1, DocumentIdV1, DocumentKind, FlowDocV1, ImplementationDocV1,
    ImplementationInputsDocV1, LandedDocV1, LiteralV1, NamesDocV1, ReadBindingsDocV1, ReadDocV1, ENSURE_MINOR,
};

use sdp_intents_spec::{
    check_flow_guarantees, FlowDocuments, GuaranteeError, Implementation, Interface, RecipeKind, SpecError,
    StepDocuments,
};

use super::recipe::Recipe;
use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::envelope::Envelope;
use crate::limits;
use crate::resolve::InterfaceMatch;
use crate::writer::Writer;

impl Build<'_, '_> {
    pub(super) fn write(
        &mut self,
        envelope: &Envelope,
        implements: &InterfaceMatch<'_>,
        message: &[u8],
        recipe: Recipe,
        cluster: sdp_intents_spec::Address,
    ) -> Option<Vec<u8>> {
        let name = self.pool.add(envelope.id.name.as_bytes());
        let message = self.pool.add(message);
        let url = self.pool.add(&recipe.url);
        limits::check(self.sink, "", "bytes in the pool", self.pool.len(), limits::POOL_BYTES);

        let interface = implements.interface.document_id;
        let mut writer = Writer::new::<ImplementationDocV1>();
        let fixed = ImplementationDocV1 {
            id: envelope.document_id,
            implements: DocumentIdV1 { version: implements.lowest, ..interface },
            cluster,
            recipe_kind: recipe.kind.into(),
            name,
            message,
            url,
            applies: writer.table(&self.applies),
            post_conditions: writer.table(&self.post_conditions),
            addresses: writer.addresses(&self.addresses),
            accounts: writer.table(&self.accounts),
            seeds: writer.table(&self.seeds),
            instructions: writer.table(&self.instructions),
            instruction_accounts: writer.table(&self.instruction_accounts),
            segments: writer.table(&self.segments),
            output_bindings: writer.table(&self.output_bindings),
            literals: writer.table::<LiteralV1>(&self.literals),
            ..ImplementationDocV1::default()
        };

        self.write_extensions(&mut writer, &recipe);

        limits::check(self.sink, "", "bytes in the pool", self.pool.len(), limits::POOL_BYTES);
        let fixed = ImplementationDocV1 { pool: writer.pool(&self.pool), ..fixed };
        let header = writer.header(DocumentKind::Implementation);
        let bytes = crate::limits::written(writer.finish(&ImplementationDocV1 { header, ..fixed }), self.sink)?;
        limits::check(self.sink, "", "bytes in the document", bytes.len(), limits::DOCUMENT_BYTES);

        self.check_document(&bytes, recipe.kind, implements);

        self.sink.is_empty().then_some(bytes)
    }

    fn write_extensions(&mut self, writer: &mut Writer, recipe: &Recipe) {
        if recipe.kind == RecipeKind::Flow {
            let flow = FlowDocV1 {
                steps: writer.table(&self.steps),
                step_inputs: writer.table(&self.step_inputs),
                conditions: writer.table(&self.conditions),
                max_tier: self.flow_tier,
            };
            writer.extension(&flow);
        }

        if let Some(shielded) = &recipe.shielded {
            writer.extension(shielded);
        }

        if recipe.kind == RecipeKind::Read {
            let read = ReadDocV1 { outputs: writer.table(&self.read_outputs) };
            writer.extension(&read);
        }

        let own_inputs = self.has_own_inputs();
        let ensures = self.ensures() || self.checks_extensions();
        let states_signers = self.stated_signers.is_some() || ensures || own_inputs;
        let declares = self.declares() || self.sets_authority() || states_signers;
        let worded = self.guarantees() || declares;
        let computes = !self.computed_outputs.is_empty() || worded;
        let binds = !self.read_bindings.is_empty() || worded;

        if !self.names.is_empty() || self.lands() || computes || binds {
            let names = NamesDocV1 { names: writer.table(&self.names) };
            writer.names(&names);
        }

        if self.lands() || computes || binds {
            let landed = self.landed_doc(writer);
            writer.landed(&landed);
        }

        if computes || binds {
            let compute = ComputeDocV1 {
                nodes: writer.table(&self.compute_nodes),
                outputs: writer.table(&self.computed_outputs),
            };
            writer.compute(&compute);
        }

        if binds {
            let bindings = writer.table(&self.read_bindings);
            writer.read_bindings(&ReadBindingsDocV1 { bindings });
        }

        if worded {
            let messages = writer.table(self.applies_messages());
            writer.applies_messages(&AppliesMessagesDocV1 { messages });
        }

        if declares {
            let declarations = DeclarationsDocV1 {
                funder_slots: writer.table(&self.funder_slots),
                account_kinds: writer.table(&self.account_kinds),
                authorities: writer.table(&self.authorities),
            };
            writer.declarations(&declarations);
        }

        if states_signers {
            writer.stated_signers(&self.stated_signers.unwrap_or_default());
        }

        if own_inputs {
            let inputs = ImplementationInputsDocV1 {
                inputs: writer.table(&self.own_inputs),
                kinds: writer.table(&self.own_input_kinds),
                sources: writer.table(&self.own_input_sources),
                binding_inputs: writer.table(&self.binding_inputs),
            };
            writer.implementation_inputs(&inputs);
        }

        if ensures {
            writer.raise_minor(ENSURE_MINOR);
        }
    }

    fn check_document(&mut self, bytes: &[u8], kind: RecipeKind, implements: &InterfaceMatch<'_>) {
        match Implementation::parse(bytes) {
            Ok(compiled) => {
                crate::limits::check_spec(sdp_intents_spec::limits::check_implementation(&compiled), self.sink);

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

    /// The landed tables: the event layouts, the bindings, and a flow's filters and outcomes.
    fn landed_doc(&mut self, writer: &mut Writer) -> LandedDocV1 {
        let mut tables = crate::event_layout::EventTables::default();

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

        LandedDocV1 {
            events: writer.table(&tables.events),
            event_fields: writer.table(&tables.fields),
            event_types: writer.table(&tables.types),
            landed: writer.table(&self.landed),
            event_filters: writer.table(&self.event_filters),
            outcomes: writer.table(&self.outcomes),
            outcome_outputs: writer.table(&self.outcome_outputs),
        }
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
