use sdp_intents_spec::wire::{AccountV1, DocumentIdV1};
use serde_json::Value;

use crate::catalog::Catalog;
use crate::diagnostic::Report;
use crate::envelope::{check_stated_spec, parse_json, read_envelope, root, states_messages};
use crate::reader::Sink;
use crate::resolve::read_implements;
use crate::scope::{Allowed, Names, Schema};
use crate::template::compile_template;

use super::own_inputs::{read_own_inputs, OwnInputDraft};
use super::{read_cluster, Build, CompiledImplementation, Later};
pub(crate) fn compile_implementation(text: &str, catalog: &Catalog) -> Result<CompiledImplementation, Report> {
    let value = parse_json(text)?;
    let mut sink = Sink::default();
    let compiled = compile(&value, catalog, &mut sink);

    sink.into_result(compiled)
}

fn compile(value: &Value, catalog: &Catalog, sink: &mut Sink) -> Option<CompiledImplementation> {
    let mut object = root(value, sink)?;
    let envelope = read_envelope(&mut object, "implementation", catalog, sink);

    let cluster = object.required("cluster", sink).and_then(|cluster| read_cluster(&cluster, sink));

    let implements = object.required("implements", sink).and_then(|node| read_implements(&node, catalog, sink))?;
    let interface_schema = &implements.interface.schema;
    let own_inputs = read_own_inputs(object.field("inputs"), interface_schema, sink);
    let own_fields = own_inputs.iter().map(|draft| draft.field.clone()).collect();
    let schema = Schema { own_inputs: own_fields, ..interface_schema.clone() };
    let mut build = Build::new(&schema, catalog, sink);

    let states = Stated { interface: &implements.interface.bytes, messages: states_messages(envelope.as_ref()) };
    let ImplementationSections { message, recipe } = read_sections(&mut build, &mut object, &own_inputs, states);

    let pointer = object.pointer().to_owned();
    let spec_1_2 = !build.names.is_empty() || build.accounts.iter().any(AccountV1::stated_payer);

    if let Some(recipe) = recipe.as_ref() {
        let later = Later {
            spec_1_2,
            spec_1_3: build.lands(),
            spec_1_6: !build.computed_outputs.is_empty(),
            spec_1_7: !build.read_bindings.is_empty(),
            spec_1_8: build.guarantees(),
            spec_1_9: build.declares() || build.sets_authority(),
            spec_1_10: build.stated_signers.is_some(),
            spec_1_12: build.ensures() || build.checks_extensions(),
            spec_1_14: build.has_own_inputs(),
        };
        let wanted = later.spec(recipe.kind);
        check_stated_spec(envelope.as_ref(), wanted, "implementation", &pointer, build.sink);
    }

    build.check_read(recipe.as_ref(), &pointer);

    if let (Some(recipe), Some(message)) = (recipe.as_ref(), message.as_ref()) {
        build.check_printed_inputs(recipe.kind, message, &implements.interface.bytes, &pointer);
        build.check_message_coverage(recipe.kind, message, &implements.interface.bytes, &pointer);
        build.check_unambiguous_message(message, &implements.interface.bytes, &pointer);
        build.check_own_inputs_printed(message, &pointer);
    }

    build.check_invocations(recipe.as_ref(), &pointer);

    object.finish(build.sink);
    build.check_limits(&pointer);

    let envelope = envelope?;
    let message = message?;
    let recipe = recipe?;
    let cluster = cluster?;

    if !build.sink.is_empty() {
        return None;
    }

    let bytes = build.write(&envelope, &implements, &message, recipe, cluster)?;

    Some(CompiledImplementation {
        id: envelope.id,
        version: envelope.version,
        document_id: envelope.document_id,
        implements: DocumentIdV1 { version: implements.lowest, ..implements.interface.document_id },
        bytes,
    })
}

struct ImplementationSections {
    message: Option<Vec<u8>>,
    recipe: Option<super::recipe::Recipe>,
}

/// The interface's bytes, and whether the document states a spec before 1.8.
#[derive(Clone, Copy)]
struct Stated<'i> {
    interface: &'i [u8],
    messages: bool,
}

fn read_sections(
    build: &mut Build<'_, '_>,
    object: &mut crate::reader::Object<'_>,
    own_inputs: &[OwnInputDraft<'_>],
    stated: Stated<'_>,
) -> ImplementationSections {
    let Stated { interface, messages: states_messages } = stated;

    if let Some(applies) = object.field("applies") {
        build.read_applies(&applies);
    }

    let reads = object.field("reads");
    build.read_bindings_of(reads.as_ref(), interface, object.pointer());
    build.write_own_inputs(own_inputs);

    let message = object.required("message", build.sink).and_then(|message| {
        let names = Names::new(build.schema, &[], Allowed { payers: false, accounts: false, builder: false });

        compile_template(&message, &names, build.sink)
    });
    if let Some(events) = object.field("events") {
        build.read_events(&events);
    }

    let recipe = object.required("recipe", build.sink).and_then(|recipe| build.read_recipe(&recipe));
    build.resolve_event_programs();
    build.resolve_account_hints();

    if let Some(landed) = object.field("landed") {
        build.read_landed(&landed);
    }

    build.read_post_conditions(object, states_messages);

    build.read_recipe_names(object, recipe.as_ref());

    if let Some(slots) = object.field("funderSlots") {
        build.read_funder_slots(&slots);
    }

    if let Some(kinds) = object.field("accountKinds") {
        build.read_account_kinds(&kinds);
    }

    if let Some(signers) = object.field("statedSigners") {
        build.read_stated_signers(&signers, interface);
    }

    build.check_declarations_build(recipe.as_ref(), object.pointer());

    ImplementationSections { message, recipe }
}
