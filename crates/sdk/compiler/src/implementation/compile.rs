use intents_spec::wire::DocumentIdV1;
use serde_json::Value;

use crate::catalog::Catalog;
use crate::diagnostic::Report;
use crate::envelope::{parse_json, read_envelope, root};
use crate::reader::Sink;
use crate::resolve::read_implements;
use crate::scope::{Allowed, Names, Schema};
use crate::template::compile_template;

use super::own_inputs::{read_own_inputs, OwnInputDraft};
use super::runs::read_runs;
use super::{read_cluster, Build, CompiledImplementation};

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
    let runs = read_runs(object.field("runs"), sink);

    let implements = object.required("implements", sink).and_then(|node| read_implements(&node, catalog, sink))?;
    let interface_schema = &implements.interface.schema;
    let own_inputs = read_own_inputs(object.field("inputs"), interface_schema, sink);
    let own_fields: Vec<_> = own_inputs.iter().map(|draft| draft.field.clone()).collect();
    let schema = Schema { own_inputs: own_fields.clone(), ..interface_schema.clone() };
    let mut build = Build::new(&schema, catalog, sink);

    let interface = &implements.interface.bytes;
    let ImplementationSections { message, recipe } = read_sections(&mut build, &mut object, &own_inputs, interface);

    let pointer = object.pointer().to_owned();
    build.check_read(recipe.as_ref(), &pointer);

    if let (Some(recipe), Some(message)) = (recipe.as_ref(), message.as_ref()) {
        build.check_printed_inputs(recipe.kind, message, &implements.interface.bytes, &pointer);
        build.check_message_coverage(message, &implements.interface.bytes, &pointer);
        build.check_own_inputs_printed(message, &pointer);
    }

    build.check_invocations(recipe.as_ref(), &pointer);

    object.finish(build.sink);
    build.check_limits(&pointer);

    let envelope = envelope?;
    let message = message?;
    let recipe = recipe?;
    let cluster = cluster?;
    build.runs = runs?;
    build.check_direct_recipe(recipe.kind, &pointer);

    if !build.sink.is_empty() {
        return None;
    }

    let bytes = build.write(&envelope, &implements, &message, recipe, cluster)?;
    build.check_unambiguous_message(&bytes, &implements.interface.bytes, &pointer);
    build.check_result_account(&bytes, &pointer);

    if !build.sink.is_empty() {
        return None;
    }

    Some(CompiledImplementation {
        id: envelope.id,
        version: envelope.version,
        document_id: envelope.document_id,
        implements: DocumentIdV1 { version: implements.lowest, ..implements.interface.document_id },
        own_inputs: own_fields,
        bytes,
    })
}

struct ImplementationSections {
    message: Option<Vec<u8>>,
    recipe: Option<super::recipe::Recipe>,
}

fn read_sections(
    build: &mut Build<'_, '_>,
    object: &mut crate::reader::Object<'_>,
    own_inputs: &[OwnInputDraft<'_>],
    interface: &[u8],
) -> ImplementationSections {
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

    build.read_post_conditions(object);

    build.read_recipe_names(object);

    if let Some(slots) = object.field("funderSlots") {
        build.read_funder_slots(&slots);
    }

    if let Some(kinds) = object.field("accountKinds") {
        build.read_account_kinds(&kinds);
    }

    if let Some(signers) = object.field("statedSigners") {
        build.read_stated_signers(&signers, interface);
    }

    if let Some(message) = object.field("storedMessage") {
        build.read_stored_message(&message);
    }

    build.check_declarations_build(recipe.as_ref(), object.pointer());

    ImplementationSections { message, recipe }
}
