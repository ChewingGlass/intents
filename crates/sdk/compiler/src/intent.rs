//! Compiles an intent: pins the interface and the implementation to the versions in the catalog,
//! and writes each input in borsh, in interface order. An intent is the operation only. The plan
//! that holds it names the payers, the cluster, and the priority fee (`plan.rs`).

use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::wire::Builder;
use intents_spec::wire::Reserved;
use intents_spec::wire::{DocumentIdV1, DocumentKind, Text};
use intents_spec::{
    version_seeds, Address, BaseType, Index, Intent, IntentDoc, IntentVersions, Versioned, REGISTRY_PROGRAM,
};
use serde_json::Value;

use crate::borsh::encode;
use crate::catalog::Catalog;
use crate::chained::{is_reference, read_reference, ChainTarget, EarlierIntents};
use crate::defaults::{Defaults, StatedInput};
use crate::diagnostic::{Code, Diagnostic, Report};
use crate::envelope::{parse_json, read_kind, root};
use crate::implementation::CompiledImplementation;
use crate::interface::CompiledInterface;
use crate::limits;
use crate::reader::{Node, Object, Sink};
use crate::resolve::{read_implementation, read_interface, InterfaceMatch};
use crate::scope::Field;
use crate::writer::Pool;

/// An intent in binary form, with the documents of the catalog that it names.
#[derive(Clone, Debug)]
pub struct CompiledIntent<'c> {
    pub bytes: Vec<u8>,
    pub interface: &'c CompiledInterface,
    pub implementation: &'c CompiledImplementation,
    /// The inputs that read a measured output of an earlier intent of the plan, in ascending order of
    /// `input`. `bytes` states zero for each one.
    pub chained: Vec<ChainedInputV1>,
}

/// What an intent can name: the documents of the catalog, and the intents before it.
#[derive(Clone, Copy)]
pub(crate) struct IntentSources<'e, 'c> {
    pub(crate) catalog: &'c Catalog,
    /// `None` for an intent outside a plan that the registry runs, which no other intent feeds.
    pub(crate) earlier: Option<EarlierIntents<'e, 'c>>,
}

impl<'c> IntentSources<'_, 'c> {
    fn alone(catalog: &'c Catalog) -> Self {
        Self { catalog, earlier: None }
    }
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

    let intent = read_intent(&mut object, IntentSources::alone(catalog), sink);
    object.finish(sink);

    intent
}

/// Reads `interface`, `implementation`, and `inputs`, the fields of an intent document
/// and of each intent of a plan.
pub(crate) fn read_intent<'c>(
    object: &mut Object<'_>,
    sources: IntentSources<'_, 'c>,
    sink: &mut Sink,
) -> Option<CompiledIntent<'c>> {
    let catalog = sources.catalog;
    let interface = object.required("interface", sink).and_then(|node| read_interface(&node, catalog, sink));
    let implementation_node = object.required("implementation", sink);
    let implementation = implementation_node.as_ref().and_then(|node| read_implementation(node, catalog, sink));

    if let (Some(interface), Some(implementation), Some(node)) = (&interface, implementation, &implementation_node) {
        check_implements(interface, implementation, node, sink);
    }

    let inputs = object.required("inputs", sink);
    let inputs = interface.as_ref().zip(inputs).and_then(|(found, node)| {
        let documents = TargetDocuments { interface: found.interface, implementation };

        read_inputs(&node, documents, sources, sink)
    });
    let interface = interface?.interface;
    let implementation = implementation?;

    let inputs = inputs?;
    let bytes = sink.is_empty().then(|| write(&inputs.borsh, sink)).flatten()?;

    Some(CompiledIntent { bytes, interface, implementation, chained: inputs.chained })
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
pub(crate) struct TargetDocuments<'c> {
    pub(crate) interface: &'c CompiledInterface,
    pub(crate) implementation: Option<&'c CompiledImplementation>,
}

/// The borsh of every input, and the inputs that an earlier intent fills.
struct Inputs {
    borsh: Vec<Vec<u8>>,
    chained: Vec<ChainedInputV1>,
}

fn read_inputs(
    node: &Node<'_>,
    documents: TargetDocuments<'_>,
    sources: IntentSources<'_, '_>,
    sink: &mut Sink,
) -> Option<Inputs> {
    let fields = documents.interface.schema.inputs.as_slice();
    let mut object = node.object(sink)?;
    let mut chained = Vec::new();
    let stated: Vec<StatedInput> = fields
        .iter()
        .zip(0u8..)
        .map(|(field, index)| match object.field(&field.name) {
            Some(value) if is_reference(&value) => {
                let target = ChainTarget { index: Index::new(index), documents, sources, read: &chained };
                let reference = read_reference(&value, field, target, sink);
                chained.extend(reference);

                reference.map_or(StatedInput::Invalid, |_| StatedInput::Chained)
            }
            value => read_input(value, field, sources.catalog, sink),
        })
        .collect();
    let own_inputs = own_inputs(documents.implementation, &mut object, sources.catalog, sink);

    let defaults = documents
        .implementation
        .and_then(|implementation| Defaults::new(&documents.interface.bytes, &implementation.bytes, fields, &stated));

    let inputs: Vec<Option<Vec<u8>>> = stated
        .iter()
        .zip(fields)
        .zip(0u8..)
        .map(|((input, field), index)| match input {
            StatedInput::Stated(bytes) => Some(bytes.clone()),
            StatedInput::Chained => Some(0u64.to_le_bytes().to_vec()),
            StatedInput::Invalid => None,
            StatedInput::Omitted => omitted_input(field, index, defaults.as_ref(), &node.pointer, sink),
        })
        .collect();

    object.finish(sink);

    Some(Inputs { borsh: inputs.into_iter().chain(own_inputs).collect::<Option<_>>()?, chained })
}

/// The implementation's own inputs, after the interface's. Each one is optional, so an
/// intent that leaves one out holds it absent.
fn own_inputs(
    implementation: Option<&CompiledImplementation>,
    object: &mut Object<'_>,
    catalog: &Catalog,
    sink: &mut Sink,
) -> Vec<Option<Vec<u8>>> {
    let fields = implementation.map(|implementation| implementation.own_inputs.as_slice()).unwrap_or_default();

    let read = |field: &Field, object: &mut Object<'_>, sink: &mut Sink| match read_input(
        object.field(&field.name),
        field,
        catalog,
        sink,
    ) {
        StatedInput::Stated(bytes) => Some(bytes),
        StatedInput::Chained | StatedInput::Invalid => None,
        StatedInput::Omitted => Some(vec![0]),
    };

    fields.iter().map(|field| read(field, object, sink)).collect()
}

/// An optional input that states `null` is absent, and its borsh starts with the tag.
fn read_input(value: Option<Node<'_>>, field: &Field, catalog: &Catalog, sink: &mut Sink) -> StatedInput {
    let optional = field.shape.optional;
    let Some(value) = value else { return StatedInput::Omitted };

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

/// A stated intent is an intent's `interface`, `implementation`, and `inputs`, which
/// compile to its document. It cannot state or hold another intent.
fn read_stated_intent(node: &Node<'_>, catalog: &Catalog, sink: &mut Sink) -> Option<Vec<u8>> {
    let mut object = node.object(sink)?;
    let compiled = read_intent(&mut object, IntentSources::alone(catalog), sink);
    object.finish(sink);
    let compiled = compiled?;

    let schema = &compiled.interface.schema;
    let holds_intent = schema
        .inputs
        .iter()
        .chain(&schema.outputs)
        .any(|field| matches!(field.shape.value_type.base, BaseType::Intent | BaseType::StatedIntent));

    if holds_intent {
        let reason = "a stated intent cannot state or hold another intent";
        sink.push(
            Diagnostic::new(Code::InvalidValue, &node.pointer, reason)
                .help("a vault cannot propose or vote in another multisig through a stored `execute`"),
        );

        return None;
    }

    let versions = IntentVersions {
        interface: version_address(DocumentKind::Interface, &compiled.interface.document_id)?,
        implementation: version_address(DocumentKind::Implementation, &compiled.implementation.document_id)?,
    };
    let value = Versioned { versions, bytes: &compiled.bytes }.to_vec();
    let len = u32::try_from(value.len()).ok()?;

    Some([&len.to_le_bytes()[..], &value].concat())
}

/// The registry's version account of `id`.
pub fn version_address(kind: DocumentKind, id: &DocumentIdV1) -> Option<Address> {
    let seeds = version_seeds(kind, id)?;
    let program = solana_address::Address::new_from_array(REGISTRY_PROGRAM.0);
    let (address, _) = solana_address::Address::try_find_program_address(&seeds, &program)?;

    Some(Address(address.to_bytes()))
}

fn write(inputs: &[Vec<u8>], sink: &mut Sink) -> Option<Vec<u8>> {
    let mut pool = Pool::default();
    let intent_inputs: Vec<Text> = inputs.iter().map(|input| pool.add(input)).collect();
    limits::check(sink, "/inputs", "bytes of inputs", pool.len(), limits::POOL_BYTES);

    let built = pool
        .bytes()
        .and_then(|pool| Builder::<IntentDoc> { flags: Reserved::ZERO, intent_inputs: &intent_inputs, pool }.build());
    let bytes = limits::written(built, sink)?;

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

        assert_eq!(intent.intent_inputs().unwrap().len(), 5);
        assert_eq!(intent.input(intents_spec::Index::new(3)).unwrap(), 100_000_000u64.to_le_bytes());
        assert_eq!(intent.input(intents_spec::Index::new(4)).unwrap(), [0]);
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

        assert_eq!(
            Intent::parse(&bytes).unwrap().input(intents_spec::Index::new(4)).unwrap(),
            [1, 2, 0, 0, 0, b'h', b'i']
        );
    }

    #[test]
    fn refuses_an_implementation_of_another_interface_version() {
        let text =
            edit(INTENT_SPL_TRANSFER, "chewing.glass/splToken.transfer@^1", "chewing.glass/splToken.transfer@^2");
        let report = compile_intent(&text, &full_catalog()).unwrap_err();

        assert_eq!(report.codes(), [Code::VersionMismatch]);
    }
}
