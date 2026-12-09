//! Compiles an intent: pins the interface and the implementation to the versions in the catalog,
//! and writes each input in borsh, in interface order. An intent is the operation only. The plan
//! that holds it names the payers, the cluster, and the priority fee (`plan.rs`).

use sdp_intents_spec::wire::{DocumentKind, IntentDocV1, PoolRefV1};
use sdp_intents_spec::{BaseType, Intent, IntentOptions};
use serde_json::Value;

use crate::borsh::encode;
use crate::catalog::Catalog;
use crate::defaults::{Defaults, StatedInput};
use crate::diagnostic::{Code, Diagnostic, Report};
use crate::envelope::{parse_json, read_kind, root};
use crate::implementation::CompiledImplementation;
use crate::interface::CompiledInterface;
use crate::limits;
use crate::reader::{Node, Object, Sink};
use crate::resolve::{read_implementation, read_interface, InterfaceMatch};
use crate::scope::Field;
use crate::writer::{Pool, Writer};

/// An intent in binary form, with the documents of the catalog that it names.
#[derive(Clone, Debug)]
pub struct CompiledIntent<'c> {
    pub bytes: Vec<u8>,
    pub interface: &'c CompiledInterface,
    pub implementation: &'c CompiledImplementation,
}

pub(crate) fn compile_intent<'c>(text: &str, catalog: &'c Catalog) -> Result<CompiledIntent<'c>, Report> {
    let value = parse_json(text)?;
    let mut sink = Sink::default();
    let compiled = compile(&value, catalog, &mut sink);

    sink.into_result(compiled)
}

fn compile<'c>(value: &Value, catalog: &'c Catalog, sink: &mut Sink) -> Option<CompiledIntent<'c>> {
    let mut object = root(value, sink)?;
    read_kind(&mut object, "intent", sink);

    let intent = read_intent(&mut object, catalog, sink);
    object.finish(sink);

    intent
}

/// Reads `interface`, `implementation`, `inputs`, and `options`, the fields of an intent document
/// and of each intent of a plan.
pub(crate) fn read_intent<'c>(
    object: &mut Object<'_>,
    catalog: &'c Catalog,
    sink: &mut Sink,
) -> Option<CompiledIntent<'c>> {
    let interface = object.required("interface", sink).and_then(|node| read_interface(&node, catalog, sink));
    let implementation_node = object.required("implementation", sink);
    let implementation = implementation_node.as_ref().and_then(|node| read_implementation(node, catalog, sink));

    if let (Some(interface), Some(implementation), Some(node)) = (&interface, implementation, &implementation_node) {
        check_implements(interface, implementation, node, sink);
    }

    let inputs = object.required("inputs", sink);
    let inputs = interface.as_ref().zip(inputs).and_then(|(found, node)| {
        let documents = TargetDocuments { interface: found.interface, implementation };

        read_inputs(&node, documents, catalog, sink)
    });
    let options = object.field("options").map_or(Some(IntentOptions::default()), |node| read_options(&node, sink));

    let interface = interface?.interface;
    let implementation = implementation?;
    let fixed = IntentDocV1 {
        interface: interface.document_id,
        implementation: implementation.document_id,
        flags: options?.to_flags(),
        ..IntentDocV1::default()
    };

    let own_inputs = implementation.own_inputs().map_or(0, |fields| fields.len());
    let bytes = sink.is_empty().then(|| write(fixed, &inputs?, own_inputs > 0, sink)).flatten()?;

    Some(CompiledIntent { bytes, interface, implementation })
}

/// The implementation must implement this interface, at a version that the interface still covers.
fn check_implements(
    interface: &InterfaceMatch<'_>,
    implementation: &CompiledImplementation,
    node: &Node<'_>,
    sink: &mut Sink,
) {
    let defined = interface.interface.document_id;
    let implements = implementation.implements;
    let same_interface = implements.publisher == defined.publisher && implements.name_hash == defined.name_hash;

    if !same_interface || !implements.version.caret_accepts(defined.version) {
        sink.push(Diagnostic::new(
            Code::InvalidValue,
            &node.pointer,
            format!("`{}` does not implement `{}` at this version", implementation.id, interface.interface.id),
        ));
    }
}

/// The documents that an intent's inputs fill. The implementation is `None` when it does not resolve.
#[derive(Clone, Copy)]
struct TargetDocuments<'c> {
    interface: &'c CompiledInterface,
    implementation: Option<&'c CompiledImplementation>,
}

fn read_inputs(
    node: &Node<'_>,
    documents: TargetDocuments<'_>,
    catalog: &Catalog,
    sink: &mut Sink,
) -> Option<Vec<Vec<u8>>> {
    let fields = documents.interface.schema.inputs.as_slice();
    let mut object = node.object(sink)?;
    let stated: Vec<StatedInput> = fields.iter().map(|field| read_input(&mut object, field, catalog, sink)).collect();
    let own_inputs = own_inputs(documents.implementation, &mut object, catalog, sink);

    let defaults = documents
        .implementation
        .and_then(|implementation| Defaults::new(&documents.interface.bytes, &implementation.bytes, fields, &stated));

    let inputs: Vec<Option<Vec<u8>>> = stated
        .iter()
        .zip(fields)
        .zip(0u8..)
        .map(|((input, field), index)| match input {
            StatedInput::Stated(bytes) => Some(bytes.clone()),
            StatedInput::Invalid => None,
            StatedInput::Omitted => omitted_input(field, index, defaults.as_ref(), &node.pointer, sink),
        })
        .collect();

    object.finish(sink);

    inputs.into_iter().chain(own_inputs).collect()
}

/// The implementation's own inputs (spec 1.14), after the interface's. Each one is optional, so an
/// intent that leaves one out holds it absent.
fn own_inputs(
    implementation: Option<&CompiledImplementation>,
    object: &mut Object<'_>,
    catalog: &Catalog,
    sink: &mut Sink,
) -> Vec<Option<Vec<u8>>> {
    let fields = match implementation.map(CompiledImplementation::own_inputs).transpose() {
        Ok(fields) => fields.unwrap_or_default(),
        Err(error) => {
            sink.push(Diagnostic::new(Code::Internal, "", format!("the implementation does not parse: {error}")));
            return vec![None];
        }
    };

    let read = |field: &Field, object: &mut Object<'_>, sink: &mut Sink| match read_input(object, field, catalog, sink)
    {
        StatedInput::Stated(bytes) => Some(bytes),
        StatedInput::Invalid => None,
        StatedInput::Omitted => Some(vec![0]),
    };

    fields.iter().map(|field| read(field, object, sink)).collect()
}

/// An optional input that states `null` is absent, and its borsh starts with the tag.
fn read_input(object: &mut Object<'_>, field: &Field, catalog: &Catalog, sink: &mut Sink) -> StatedInput {
    let optional = field.shape.optional;
    let Some(value) = object.field(&field.name) else { return StatedInput::Omitted };

    let bytes = match value.value.is_null() {
        true if optional => Some(vec![0]),
        _ if field.shape.value_type.base == BaseType::StatedIntent => read_stated_intent(&value, catalog, sink),
        _ if optional => encode(&value, field.shape.value_type, sink).map(|bytes| [&[1], &bytes[..]].concat()),
        _ => encode(&value, field.shape.value_type, sink),
    };

    bytes.map_or(StatedInput::Invalid, StatedInput::Stated)
}

/// An input that the intent leaves out takes its default, else it is absent when it is optional.
fn omitted_input(
    field: &Field,
    index: u8,
    defaults: Option<&Defaults<'_>>,
    pointer: &str,
    sink: &mut Sink,
) -> Option<Vec<u8>> {
    if let Some(bytes) = defaults.and_then(|defaults| defaults.fill(index)) {
        return Some(bytes);
    }

    if field.shape.optional {
        return Some(vec![0]);
    }

    let missing = Diagnostic::new(Code::MissingKey, pointer, format!("missing the input `{}`", field.name));
    let missing = match defaults.is_some_and(|defaults| defaults.has_unprinted_default(index)) {
        true => missing.help("the implementation's message does not print the input, so its default does not apply"),
        false => missing,
    };
    sink.push(missing);

    None
}

/// A stated intent is an intent's `interface`, `implementation`, `inputs`, and `options`, which
/// compile to its document. It cannot state or hold another intent.
fn read_stated_intent(node: &Node<'_>, catalog: &Catalog, sink: &mut Sink) -> Option<Vec<u8>> {
    let mut object = node.object(sink)?;
    let compiled = read_intent(&mut object, catalog, sink);
    object.finish(sink);
    let compiled = compiled?;

    let schema = &compiled.interface.schema;
    let holds_intent = schema
        .inputs
        .iter()
        .chain(&schema.outputs)
        .any(|field| matches!(field.shape.value_type.base, BaseType::Intent | BaseType::StatedIntent));

    if holds_intent {
        sink.push(Diagnostic::new(
            Code::InvalidValue,
            &node.pointer,
            "a stated intent cannot state or hold another intent",
        ));

        return None;
    }

    let len = u32::try_from(compiled.bytes.len()).ok()?;

    Some([&len.to_le_bytes()[..], &compiled.bytes].concat())
}

fn read_options(node: &Node<'_>, sink: &mut Sink) -> Option<IntentOptions> {
    let mut object = node.object(sink)?;
    let defaults = IntentOptions::default();
    let flag =
        |node: Option<Node<'_>>, default: bool, sink: &mut Sink| node.map_or(Some(default), |node| node.bool(sink));

    let assertions = flag(object.field("assertions"), defaults.assertions, sink);
    let verify_intent = flag(object.field("verifyIntent"), defaults.verify_intent, sink);
    object.finish(sink);

    Some(IntentOptions { assertions: assertions?, verify_intent: verify_intent? })
}

/// An intent that holds an implementation input states spec 1.14, so an older reader refuses it.
fn write(fixed: IntentDocV1, inputs: &[Vec<u8>], own_inputs: bool, sink: &mut Sink) -> Option<Vec<u8>> {
    let mut pool = Pool::default();
    let ranges: Vec<PoolRefV1> = inputs.iter().map(|input| pool.add(input)).collect();
    limits::check(sink, "/inputs", "bytes of inputs", pool.len(), limits::POOL_BYTES);

    let mut writer = Writer::new::<IntentDocV1>();

    if own_inputs {
        writer.raise_minor(sdp_intents_spec::wire::IMPLEMENTATION_INPUTS_MINOR);
    }

    let fixed = IntentDocV1 { inputs: writer.table(&ranges), pool: writer.pool(&pool), ..fixed };
    let header = writer.header(DocumentKind::Intent);
    let bytes = limits::written(writer.finish(&IntentDocV1 { header, ..fixed }), sink)?;

    if let Err(error) = Intent::parse(&bytes) {
        sink.push(Diagnostic::new(Code::Internal, "", format!("the compiled intent does not parse: {error}")));
    }

    sink.is_empty().then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{edit, full_catalog, INTENT_SPL_TRANSFER};

    #[test]
    fn writes_each_input_in_interface_order() {
        let bytes = compile_intent(INTENT_SPL_TRANSFER, &full_catalog()).unwrap().bytes;
        let intent = Intent::parse(&bytes).unwrap();

        assert_eq!(intent.inputs().unwrap().len(), 5);
        assert_eq!(intent.input(3).unwrap(), 100_000_000u64.to_le_bytes());
        assert_eq!(intent.input(4).unwrap(), [0]);
        assert_eq!(intent.implementation().version.major.get(), 1);
    }

    #[test]
    fn names_the_input_that_a_typo_meant() {
        let text = edit(INTENT_SPL_TRANSFER, r#""amount": "100000000""#, r#""amout": "100000000""#);
        let report = compile_intent(&text, &full_catalog()).unwrap_err();

        assert_eq!(report.codes(), [Code::MissingKey, Code::UnknownKey]);
        assert_eq!(report.diagnostics[1].help.as_deref(), Some("did you mean `amount`?"));
    }

    #[test]
    fn a_memo_is_an_optional_string() {
        let text = edit(INTENT_SPL_TRANSFER, r#""memo": null"#, r#""memo": "hi""#);
        let bytes = compile_intent(&text, &full_catalog()).unwrap().bytes;

        assert_eq!(Intent::parse(&bytes).unwrap().input(4).unwrap(), [1, 2, 0, 0, 0, b'h', b'i']);
    }

    /// A stated flow carries a step's versions in place of its intent, and the registry derives the
    /// intent. The derived bytes must be the ones that this compiler writes.
    #[test]
    fn a_derived_step_intent_is_the_compiled_intent() {
        let definition = |path: &str| {
            std::fs::read_to_string(format!(
                "{}/../../definitions/chewing.glass/{}.json",
                env!("CARGO_MANIFEST_DIR"),
                path.replace('.', "/")
            ))
            .unwrap()
        };
        let mut catalog = crate::test_support::publishers();
        for interface in ["program.release", "program.upgrade", "program.setIdl"] {
            catalog.compile_interface(&definition(&format!("interfaces/{interface}"))).unwrap();
        }
        for implementation in ["bpf.program.upgrade", "pmp.program.setIdl", "bpf.program.release"] {
            catalog.compile_implementation(&definition(&format!("implementations/{implementation}"))).unwrap();
        }

        let [authority, program, buffer, idl_buffer] =
            [1u8, 2, 3, 4].map(|byte| bs58::encode([byte; 32]).into_string());
        let intent = |interface: &str, implementation: &str, inputs: String| {
            let text = format!(
                r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/{interface}",
                    "implementation": "chewing.glass/{implementation}", "inputs": {{ {inputs} }},
                    "options": {{ "assertions": false }} }}"#
            );

            compile_intent(&text, &catalog).unwrap()
        };
        let flow = intent(
            "program.release@^2",
            "bpf.program.release@^2",
            format!(
                r#""authority": "{authority}", "program": "{program}", "buffer": "{buffer}",
                   "idlBuffer": "{idl_buffer}""#
            ),
        );
        let steps = [
            intent(
                "program.upgrade@^2",
                "bpf.program.upgrade@^2",
                format!(r#""authority": "{authority}", "program": "{program}", "buffer": "{buffer}""#),
            ),
            intent(
                "program.setIdl@^1",
                "pmp.program.setIdl@^1",
                format!(r#""authority": "{authority}", "program": "{program}", "buffer": "{idl_buffer}""#),
            ),
        ];

        for (step, position) in steps.iter().map(|step| &step.bytes).zip(0u8..) {
            let parsed = Intent::parse(step).unwrap();
            let derived = sdp_intents_spec::DerivedStepIntent {
                flow: sdp_intents_spec::Implementation::parse(&flow.implementation.bytes).unwrap(),
                flow_intent: Intent::parse(&flow.bytes).unwrap(),
                step: position,
                versions: sdp_intents_spec::StepVersions {
                    interface: parsed.interface().version,
                    implementation: parsed.implementation().version,
                },
            };
            let mut bytes = vec![0; derived.byte_len().unwrap()];
            derived.write(&mut bytes).unwrap();

            assert_eq!(&bytes, step);
        }
    }

    #[test]
    fn refuses_an_implementation_of_another_interface_version() {
        let text =
            edit(INTENT_SPL_TRANSFER, "chewing.glass/splToken.transfer@^1", "chewing.glass/splToken.transfer@^2");
        let report = compile_intent(&text, &full_catalog()).unwrap_err();

        assert_eq!(report.codes(), [Code::VersionMismatch]);
    }
}
