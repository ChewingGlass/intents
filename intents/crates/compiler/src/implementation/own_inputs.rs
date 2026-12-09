//! `"inputs"`: the inputs that an implementation declares itself (spec 1.14, `DESIGN.md` 4.21),
//! such as the pool of an Orca swap. Each one is optional, and the message prints it. A client fills
//! it `from` a read that the implementation binds, and a person can state another value.

use sdp_intents_spec::wire::{InputKindV1, InputSourceV1, InputV1, ValueRefV1};
use sdp_intents_spec::{InputSource, Placeholder, Template, TemplateScope, ValueType};

use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::Shape;
use crate::interface::check_unique;
use crate::reader::{Node, Sink};
use crate::reference::is_name;
use crate::scope::{Field, Schema};
use crate::value_type::read_value_type;

/// An implementation input as JSON states it.
pub(super) struct OwnInputDraft<'v> {
    pub(super) field: Field,
    name_node: Node<'v>,
    label_kind: Option<String>,
    from: Option<Node<'v>>,
}

/// An output of a read that the implementation binds, for the `from` of an input.
pub(super) struct BoundRead {
    pub(super) name: String,
    pub(super) outputs: Vec<Field>,
    /// The interface declares no read of this name (spec 1.14).
    pub(super) own: bool,
}

/// Each input is optional, takes no name of an interface input, and takes no key that only an
/// interface input has, such as `signer`, `new`, `default` or `display`.
pub(super) fn read_own_inputs<'v>(
    node: Option<Node<'v>>,
    interface: &Schema,
    sink: &mut Sink,
) -> Vec<OwnInputDraft<'v>> {
    let nodes = node.and_then(|node| node.array(sink)).unwrap_or_default();
    let drafts: Vec<OwnInputDraft<'v>> =
        nodes.iter().filter_map(|node| read_own_input(node, interface, sink)).collect();

    check_unique(drafts.iter().map(|draft| (draft.field.name.as_str(), &draft.name_node)), sink);
    drafts
}

fn read_own_input<'v>(node: &Node<'v>, interface: &Schema, sink: &mut Sink) -> Option<OwnInputDraft<'v>> {
    let mut object = node.object(sink)?;
    let name_node = object.required("name", sink);
    let value_type = object.required("type", sink).and_then(|value_type| read_value_type(&value_type, sink));
    let optional = object.required("optional", sink).and_then(|optional| optional.bool(sink));
    let label_kind = object.field("labelKind").and_then(|kind| read_label_kind(&kind, sink));
    let from = object.field("from");
    object.finish(sink);

    let name_node = name_node?;
    let name = name_node.str(sink)?;
    let taken = interface.inputs.iter().any(|field| field.name == name);
    let finding = match (is_name(name), taken, optional) {
        (false, ..) => Some(format!("`{name}` is not a name: use letters, digits and `_`")),
        (true, true, _) => Some(format!("the interface has an input `{name}`, so the implementation cannot take it")),
        (true, false, Some(false)) => Some("an implementation input is optional".to_owned()),
        (true, false, _) => None,
    };

    if let Some(finding) = finding {
        sink.push(Diagnostic::new(Code::InvalidValue, &name_node.pointer, finding));
        return None;
    }

    let shape = Shape { value_type: intent_free(value_type?, &name_node, sink)?, optional: optional? };

    Some(OwnInputDraft { field: Field { name: name.to_owned(), shape }, name_node, label_kind, from })
}

fn intent_free(value_type: ValueType, node: &Node<'_>, sink: &mut Sink) -> Option<ValueType> {
    if matches!(value_type.base, sdp_intents_spec::BaseType::Intent | sdp_intents_spec::BaseType::StatedIntent) {
        sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, "an implementation input holds no intent"));
        return None;
    }

    Some(value_type)
}

fn read_label_kind(kind: &Node<'_>, sink: &mut Sink) -> Option<String> {
    let text = kind.str(sink)?;

    match sdp_intents_spec::labels::check_kind(text) {
        Ok(()) => Some(text.to_owned()),
        Err(error) => {
            sink.push(Diagnostic::new(Code::InvalidValue, &kind.pointer, error.to_string()));
            None
        }
    }
}

impl Build<'_, '_> {
    /// Writes each input, its label kind, and its source. A source names a read that the
    /// implementation binds, so the bindings are read first.
    pub(super) fn write_own_inputs(&mut self, drafts: &[OwnInputDraft<'_>]) {
        for (draft, index) in drafts.iter().zip(0u8..) {
            let name = self.pool.add(draft.field.name.as_bytes());
            self.own_inputs.push(InputV1::new(name, draft.field.shape.value_type, false, true, ValueRefV1::default()));

            if let Some(kind) = &draft.label_kind {
                let kind = self.pool.add(kind.as_bytes());
                self.own_input_kinds.push(InputKindV1 { input: index, kind });
            }

            let source = draft.from.as_ref().and_then(|from| self.own_input_source(from, draft.field.shape.value_type));

            if let Some(source) = source {
                self.own_input_sources.push(InputSourceV1::new(index, source));
            }
        }
    }

    /// `{reads.route.outputs.pool}`: an output of a bound read, of the input's type.
    fn own_input_source(&mut self, node: &Node<'_>, value_type: ValueType) -> Option<InputSource> {
        let text = node.str(self.sink)?;
        let parsed = text
            .strip_prefix("{reads.")
            .and_then(|rest| rest.strip_suffix('}'))
            .and_then(|rest| rest.split_once(".outputs."));
        let Some((read_name, output_name)) = parsed else {
            self.sink.push(
                Diagnostic::new(Code::BadTemplate, &node.pointer, format!("`{text}` names no read output")).help(
                    "name an output of a read that the implementation binds, such as `{reads.route.outputs.pool}`",
                ),
            );
            return None;
        };

        let Some(position) = self.bound_reads.iter().position(|read| read.name == read_name) else {
            let finding = format!("the implementation binds no read `{read_name}`");
            self.sink.push(Diagnostic::new(Code::UnknownReference, &node.pointer, finding));
            return None;
        };

        let output = self.bound_reads.get(position)?.outputs.iter().find(|output| output.name == output_name);
        let finding = match output {
            None => format!("the read `{read_name}` has no output `{output_name}`"),
            Some(output) if output.shape.value_type != value_type => {
                format!("the output `{output_name}` is of another type than the input that it fills")
            }
            Some(_) => {
                let read = self.fit(position, "read bindings")?;

                return Some(InputSource::From { read, output: self.pool.add(output_name.as_bytes()) });
            }
        };

        self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, finding));
        None
    }

    /// The message prints every implementation input, so the signed text names each value. The
    /// spec refuses an implementation that hides one, and this finding says which.
    pub(super) fn check_own_inputs_printed(&mut self, message: &[u8], pointer: &str) {
        let Ok(template) = Template::parse(message, TemplateScope::VALUES) else { return };
        let printed =
            |index: u8| template.placeholders().any(|found| found == Ok(Placeholder::ImplementationInput(index)));
        let unprinted: Vec<String> = self
            .schema
            .own_inputs
            .iter()
            .zip(0u8..)
            .filter(|(_, index)| !printed(*index))
            .map(|(field, _)| field.name.clone())
            .collect();

        for name in unprinted {
            self.sink.push(
                Diagnostic::new(
                    Code::UnprintedInput,
                    &format!("{pointer}/message"),
                    format!("the message does not print `{{inputs.{name}}}`, which the implementation declares"),
                )
                .help(format!("print `{{inputs.{name}}}` in the message, so the signer reads its value")),
            );
        }
    }

    /// Whether the implementation holds a field of spec 1.14: an own input, a binding input, a read
    /// of its own, or an `optionEquals` check.
    pub(super) fn has_own_inputs(&self) -> bool {
        let own_reads = self.bound_reads.iter().any(|read| read.own);

        !self.own_inputs.is_empty() || !self.binding_inputs.is_empty() || own_reads || self.checks_options()
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_spec::{Implementation, InputSource, Intent, ValueRef, ValueSource};

    use crate::diagnostic::Code;
    use crate::test_support::{catalog, edit, SOLANA_ORG};
    use crate::Catalog;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/implementation-inputs");

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{FIXTURES}/{name}.json")).unwrap()
    }

    /// `token.transfer` and the read that fills the pool.
    fn with_route() -> Catalog {
        let mut catalog = catalog();
        catalog.compile_interface(&fixture("route-interface")).unwrap();
        catalog.compile_implementation(&fixture("route")).unwrap();

        catalog
    }

    fn codes(text: &str) -> Vec<Code> {
        with_route().compile_implementation(text).err().map(|report| report.codes()).unwrap_or_default()
    }

    fn token_transfer(catalog: &Catalog) -> Vec<u8> {
        catalog.interfaces().find(|interface| interface.id.name == "token.transfer").unwrap().bytes.clone()
    }

    fn organizations() -> crate::Organizations {
        crate::Organizations::from([(SOLANA_ORG, "chewing.glass".to_owned())])
    }

    #[test]
    fn writes_an_own_input_its_source_and_the_bound_inputs() {
        let mut catalog = with_route();
        let bytes = catalog.compile_implementation(&fixture("transfer")).unwrap().bytes.clone();
        let implementation = Implementation::parse(&bytes).unwrap();

        assert_eq!(implementation.spec_minor(), 14);
        assert_eq!(
            implementation.message().unwrap().as_bytes(),
            b"transfer {i3} SOL from {i0} to {i1} through pool {x0}"
        );
        assert_eq!(implementation.implementation_inputs().unwrap().len(), 1);
        assert_eq!(implementation.implementation_input_kind(0), Ok(Some("pool")));
        assert!(matches!(implementation.implementation_input_source(0), Ok(Some(InputSource::From { read: 0, .. }))));

        let bound: Vec<_> = implementation.bound_inputs(0).unwrap().map(Result::unwrap).collect();
        let values: Vec<ValueRef> = bound.iter().map(|input| input.value).collect();
        assert_eq!(
            values,
            [ValueRef { source: ValueSource::Input, index: 2 }, ValueRef { source: ValueSource::Input, index: 3 }]
        );
    }

    #[test]
    fn an_implementation_with_own_inputs_decompiles_to_the_same_bytes() {
        let mut catalog = with_route();
        let interface = token_transfer(&catalog);
        let bytes = catalog.compile_implementation(&fixture("transfer")).unwrap().bytes.clone();
        let json = crate::decompile_implementation(&bytes, &interface, &organizations()).unwrap();

        assert_eq!(json["inputs"][0]["from"], "{reads.route.outputs.pool}");
        assert_eq!(json["reads"]["route"]["inputs"]["amount"], "{inputs.amount}");
        assert_eq!(with_route().compile_implementation(&json.to_string()).unwrap().bytes, bytes);
    }

    #[test]
    fn the_message_prints_each_own_input() {
        let hidden = edit(&fixture("transfer"), " through pool {inputs.pool}", "");

        assert!(codes(&hidden).contains(&Code::UnprintedInput));
    }

    #[test]
    fn an_own_input_is_optional_and_takes_no_name_of_the_interface() {
        let transfer = fixture("transfer");
        let required =
            edit(&transfer, r#""type": "address", "optional": true"#, r#""type": "address", "optional": false"#);
        assert!(codes(&required).contains(&Code::InvalidValue));

        let signer =
            edit(&transfer, r#""optional": true, "labelKind""#, r#""optional": true, "signer": true, "labelKind""#);
        assert!(!codes(&signer).is_empty());

        let taken = edit(&transfer, r#"{ "name": "pool", "type": "address""#, r#"{ "name": "memo", "type": "address""#);
        assert!(codes(&taken).contains(&Code::InvalidValue));
    }

    #[test]
    fn a_source_names_a_bound_read_and_an_output_of_its_type() {
        let transfer = fixture("transfer");
        let unbound = edit(&transfer, "{reads.route.outputs.pool}", "{reads.quote.outputs.pool}");
        assert!(codes(&unbound).contains(&Code::UnknownReference));

        let missing = edit(&transfer, "{reads.route.outputs.pool}", "{reads.route.outputs.price}");
        assert!(codes(&missing).contains(&Code::InvalidValue));
    }

    #[test]
    fn a_read_of_its_own_binds_each_required_input() {
        let transfer = fixture("transfer");
        let partial = edit(&transfer, r#", "amount": "{inputs.amount}" }"#, " }");
        assert!(codes(&partial).contains(&Code::MissingKey));

        let unknown = edit(&transfer, r#""amount": "{inputs.amount}""#, r#""amount": "{inputs.amount}", "fee": "1""#);
        assert!(codes(&unknown).contains(&Code::UnknownReference));

        let typed = edit(&transfer, r#""amount": "{inputs.amount}""#, r#""amount": "{inputs.to}""#);
        assert!(codes(&typed).contains(&Code::InvalidValue));

        let literal = edit(&transfer, r#""amount": "{inputs.amount}""#, r#""amount": "5""#);
        assert_eq!(codes(&literal), []);
    }

    #[test]
    fn an_own_input_states_spec_1_14() {
        let older = edit(&fixture("transfer"), "sdp-intents@1.14", "sdp-intents@1.8");

        assert!(codes(&older).contains(&Code::InvalidValue));
    }

    /// The intent holds the interface's five inputs and then the pool, and states spec 1.14.
    #[test]
    fn an_intent_names_an_own_input_beside_the_interface_inputs() {
        let mut catalog = with_route();
        let implementation = catalog.compile_implementation(&fixture("transfer")).unwrap().bytes.clone();
        let interface = token_transfer(&catalog);
        let bytes = catalog.compile_intent(&fixture("intent")).unwrap().bytes;
        let intent = Intent::parse(&bytes).unwrap();

        assert_eq!(intent.inputs().unwrap().len(), 6);
        assert_eq!(intent.spec_minor(), 14);
        assert_eq!(intent.input(5).unwrap().first(), Some(&1));

        let documents = crate::IntentDocumentBytes { interface: &interface, implementation: &implementation };
        let json = crate::decompile_intent(&bytes, documents, &organizations()).unwrap();
        assert_eq!(json["inputs"]["pool"], "75cFnbvdn4ZXf5SoY4JMrY2PvWgb1FrxqGLw8NtaHwpE");

        let absent = edit(&fixture("intent"), ",\n    \"pool\": \"75cFnbvdn4ZXf5SoY4JMrY2PvWgb1FrxqGLw8NtaHwpE\"", "");
        let bytes = catalog.compile_intent(&absent).unwrap().bytes;
        assert_eq!(Intent::parse(&bytes).unwrap().input(5).unwrap(), [0]);
    }

    /// A flow binds only the step interface's inputs, so it cannot pin a step implementation that
    /// declares inputs of its own.
    #[test]
    fn a_flow_refuses_a_step_that_declares_own_inputs() {
        let mut catalog = with_route();
        catalog.compile_interface(&fixture("flow-interface")).unwrap();
        catalog.compile_implementation(&fixture("transfer")).unwrap();
        let report = catalog.compile_implementation(&fixture("flow")).unwrap_err();
        let finding = report.diagnostics.iter().find(|diagnostic| diagnostic.code == Code::InvalidValue).unwrap();
        assert_eq!(finding.pointer, "/recipe/steps/0/intent/implementation");
        assert!(finding.message.contains("declares inputs of its own"), "{}", finding.message);

        let mut plain = catalog_with_flow_interface();
        plain.compile_implementation(&fixture("transfer-without-pool")).unwrap();
        assert!(plain.compile_implementation(&fixture("flow")).is_ok());
    }

    fn catalog_with_flow_interface() -> Catalog {
        let mut catalog = catalog();
        catalog.compile_interface(&fixture("flow-interface")).unwrap();

        catalog
    }
}
