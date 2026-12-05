//! An interface's input sources (`DESIGN.md`, 4.21): the read interfaces that a client runs before it
//! plans, and for each input a read's output, a default, or a fresh key. From spec 1.10 an intent
//! output takes its witness from a read's `intent` output, with the rent payer from an address output.

use sdp_intents_spec::wire::{
    DocumentIdV1, DocumentRefV1, InputSourceV1, InterfaceReadV1, LiteralV1, ReadInputV1, ValueRefV1, WitnessSourceV1,
};
use sdp_intents_spec::{BaseType, InputSource, ValueRef, ValueSource, ValueType};

use crate::catalog::Catalog;
use crate::diagnostic::{Code, Diagnostic};
use crate::interface::CompiledInterface;
use crate::reader::{Node, Sink};
use crate::reference::{is_name, parse_value, ValueText};
use crate::resolve::{read_interface, InterfaceMatch};
use crate::scope::{Field, Names};
use crate::spans::escape_pointer;

use super::{Build, InputDraft, OutputDraft};

/// Where an input's value comes from, as JSON states it.
pub(super) enum SourceDraft<'v> {
    From(Node<'v>),
    Default(Node<'v>),
    New(Node<'v>),
}

/// An output of a read, by the read's index and the output's name.
struct ReadOutput {
    read: u8,
    output: sdp_intents_spec::wire::PoolRefV1,
}

/// A read whose interface resolved, kept for the `from` of each input.
struct ResolvedRead<'c> {
    name: String,
    interface: &'c CompiledInterface,
}

#[derive(Default)]
pub(super) struct SourceTables {
    pub(super) reads: Vec<InterfaceReadV1>,
    pub(super) read_inputs: Vec<ReadInputV1>,
    pub(super) input_sources: Vec<InputSourceV1>,
    pub(super) literals: Vec<LiteralV1>,
    pub(super) witness_sources: Vec<WitnessSourceV1>,
}

/// `"from"` and `"rentPayer"` of an intent output, as JSON states them.
pub(super) struct WitnessDraft<'v> {
    from: Node<'v>,
    rent_payer: Node<'v>,
}

/// An output's witness source: both keys, or neither.
pub(super) fn read_witness<'v>(
    from: Option<Node<'v>>,
    rent_payer: Option<Node<'v>>,
    output: &Node<'v>,
    sink: &mut Sink,
) -> Option<WitnessDraft<'v>> {
    match (from, rent_payer) {
        (Some(from), Some(rent_payer)) => Some(WitnessDraft { from, rent_payer }),
        (None, None) => None,
        (Some(_), None) | (None, Some(_)) => {
            sink.push(Diagnostic::new(
                Code::MissingKey,
                &output.pointer,
                "a witness source names both `from` and `rentPayer`",
            ));
            None
        }
    }
}

impl SourceTables {
    pub(super) fn is_empty(&self) -> bool {
        self.reads.is_empty() && self.input_sources.is_empty() && self.witness_sources.is_empty()
    }
}

/// `"from"`, `"default"`, or `"new": true`, at most one of them.
pub(super) fn read_source<'v>(
    from: Option<Node<'v>>,
    default: Option<Node<'v>>,
    new: Option<Node<'v>>,
    sink: &mut Sink,
) -> Option<SourceDraft<'v>> {
    match (from, default, new) {
        (None, None, None) => None,
        (Some(node), None, None) => Some(SourceDraft::From(node)),
        (None, Some(node), None) => Some(SourceDraft::Default(node)),
        (None, None, Some(node)) => match node.bool(sink)? {
            true => Some(SourceDraft::New(node)),
            false => None,
        },
        (Some(node), _, _) | (None, Some(node), _) => {
            sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                "an input takes one of `from`, `default`, and `new`",
            ));
            None
        }
    }
}

impl Build {
    /// The reads and each input's source. A read interface takes only defaults.
    pub(super) fn sources(
        &mut self,
        reads: Option<Node<'_>>,
        drafts: &[InputDraft<'_>],
        outputs: &[OutputDraft<'_>],
        names: &Names<'_>,
        catalog: &Catalog,
    ) -> SourceTables {
        let mut tables = SourceTables::default();
        let resolved = match reads {
            Some(node) if names.schema.read => {
                self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, "a read interface states no reads"));
                Vec::new()
            }
            Some(node) => self.reads(&node, names, catalog, &mut tables),
            None => Vec::new(),
        };

        for (draft, index) in drafts.iter().zip(0u8..) {
            let Some(source) = &draft.source else { continue };

            if let Some(source) = self.input_source(draft, index, source, &resolved, names, &mut tables) {
                tables.input_sources.push(InputSourceV1::new(index, source));
            }
        }

        for (draft, output) in outputs.iter().zip(0u8..) {
            let Some(witness) = &draft.witness else { continue };

            if let Some(source) = self.witness_source(draft, output, witness, &resolved) {
                tables.witness_sources.push(source);
            }
        }

        tables
    }

    /// An intent output's witness is a read's `intent` output, and its rent payer an address output
    /// of the same read.
    fn witness_source(
        &mut self,
        draft: &OutputDraft<'_>,
        output: u8,
        witness: &WitnessDraft<'_>,
        reads: &[ResolvedRead<'_>],
    ) -> Option<WitnessSourceV1> {
        if draft.field.shape.value_type != (ValueType { base: BaseType::Intent, array: false }) {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &witness.from.pointer,
                "only an `intent` output takes a witness",
            ));
            return None;
        }

        let stated = ValueType { base: BaseType::StatedIntent, array: false };
        let address = ValueType { base: BaseType::Address, array: false };
        let intent = self.read_output_reference(&witness.from, stated, reads);
        let rent_payer = self.read_output_reference(&witness.rent_payer, address, reads);
        let (Some(intent), Some(rent_payer)) = (intent, rent_payer) else { return None };

        if intent.read != rent_payer.read {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &witness.rent_payer.pointer,
                "the rent payer is an output of the read that gives the witness",
            ));
            return None;
        }

        Some(WitnessSourceV1 { output, read: intent.read, intent: intent.output, rent_payer: rent_payer.output })
    }

    fn reads<'c>(
        &mut self,
        node: &Node<'_>,
        names: &Names<'_>,
        catalog: &'c Catalog,
        tables: &mut SourceTables,
    ) -> Vec<ResolvedRead<'c>> {
        let entries = node.array(&mut self.sink).unwrap_or_default();
        let mut resolved: Vec<ResolvedRead<'c>> = Vec::new();

        for entry in entries {
            let Some(mut object) = entry.object(&mut self.sink) else { continue };
            let name_node = object.required("name", &mut self.sink);
            let interface_node = object.required("interface", &mut self.sink);
            let inputs_node = object.field("inputs");
            object.finish(&mut self.sink);

            let name = name_node.as_ref().and_then(|node| self.read_name(node, &resolved));
            let interface = interface_node.as_ref().and_then(|node| self.read_interface(node, catalog));
            let (Some(name), Some(interface), Some(name_node)) = (name, interface, name_node) else { continue };

            let first = tables.read_inputs.len();
            if let Some(inputs) = inputs_node {
                self.read_inputs(&inputs, &interface.interface.schema.inputs, names, tables);
            }

            let Some(inputs) = self.range(first, tables.read_inputs.len(), &name_node.pointer) else { continue };
            let document = interface.interface;
            tables.reads.push(InterfaceReadV1 {
                name: self.pool.add(name.as_bytes()),
                interface: DocumentRefV1 {
                    id: DocumentIdV1 { version: interface.lowest, ..document.document_id },
                    name: self.pool.add(document.id.name.as_bytes()),
                },
                inputs,
            });
            resolved.push(ResolvedRead { name, interface: document });
        }

        resolved
    }

    fn read_name(&mut self, node: &Node<'_>, earlier: &[ResolvedRead<'_>]) -> Option<String> {
        let name = node.str(&mut self.sink)?;
        let finding = match (is_name(name), earlier.iter().any(|read| read.name == name)) {
            (false, _) => format!("`{name}` is not a name: start with a lowercase letter, then letters and digits"),
            (true, true) => format!("the read `{name}` is already named"),
            (true, false) => return Some(name.to_owned()),
        };

        self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, finding));
        None
    }

    fn read_interface<'c>(&mut self, node: &Node<'_>, catalog: &'c Catalog) -> Option<InterfaceMatch<'c>> {
        let found = read_interface(node, catalog, &mut self.sink)?;

        if !found.interface.schema.read {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                format!("`{}` is not a read interface", found.interface.id),
            ));
            return None;
        }

        Some(found)
    }

    /// `{ "amount": "{inputs.amount}", "slippageBps": "50" }`. A read input that the object leaves out is
    /// an option of the action, which takes the read interface's default.
    fn read_inputs(&mut self, node: &Node<'_>, fields: &[Field], names: &Names<'_>, tables: &mut SourceTables) {
        let Some(map) = node.value.as_object() else {
            self.sink.push(Diagnostic::new(Code::WrongType, &node.pointer, "expected an object"));
            return;
        };

        for (key, value) in map {
            let entry = Node { value, pointer: format!("{}/{}", node.pointer, escape_pointer(key)) };
            let Some(field) = fields.iter().find(|field| field.name == *key) else {
                self.sink.push(
                    Diagnostic::new(Code::UnknownReference, &entry.pointer, format!("the read has no input `{key}`"))
                        .at_key(),
                );
                continue;
            };

            if let Some(value) = self.bound_value(&entry, field.shape.value_type, names, tables) {
                tables.read_inputs.push(ReadInputV1 { name: self.pool.add(key.as_bytes()), value });
            }
        }
    }

    /// An input of this interface of the same type, or a literal of that type.
    fn bound_value(
        &mut self,
        node: &Node<'_>,
        value_type: ValueType,
        names: &Names<'_>,
        tables: &mut SourceTables,
    ) -> Option<ValueRefV1> {
        let text = match node.value.as_str() {
            Some(text) => parse_value(text),
            None => Ok(ValueText::Literal(String::new())),
        };

        match text {
            Ok(ValueText::Reference(reference)) => {
                let resolved = names.resolve(reference, &node.pointer, &mut self.sink)?;
                let input = resolved.value.source == u8::from(ValueSource::Input);

                if !input || resolved.shape.value_type != value_type {
                    self.sink.push(Diagnostic::new(
                        Code::InvalidValue,
                        &node.pointer,
                        "the value names an input of the same type, or is a literal",
                    ));
                    return None;
                }

                Some(resolved.value)
            }
            Ok(ValueText::Literal(_)) => {
                let bytes = crate::borsh::encode(node, value_type, &mut self.sink)?;
                let index = self.fit(tables.literals.len(), &node.pointer)?;
                tables.literals.push(LiteralV1 { value_type: value_type.into(), bytes: self.pool.add(&bytes) });

                Some(ValueRefV1 { source: ValueSource::Literal.into(), index })
            }
            Err(reason) => {
                self.sink.push(Diagnostic::new(Code::BadTemplate, &node.pointer, reason));
                None
            }
        }
    }

    fn input_source(
        &mut self,
        draft: &InputDraft<'_>,
        index: u8,
        source: &SourceDraft<'_>,
        reads: &[ResolvedRead<'_>],
        names: &Names<'_>,
        tables: &mut SourceTables,
    ) -> Option<InputSource> {
        let value_type = draft.field.shape.value_type;
        let key = matches!(value_type, ValueType { base: BaseType::Address | BaseType::Mint, array: false });

        let (node, problem) = match source {
            SourceDraft::New(node) => (node, (!draft.signer || !key).then_some("only a signer address takes `new`")),
            SourceDraft::From(node) | SourceDraft::Default(node) => (
                node,
                draft.signer.then_some("a signer takes no `from` or `default`: the client signs with its own key"),
            ),
        };

        if let Some(problem) = problem {
            self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, problem));
            return None;
        }

        match source {
            SourceDraft::New(_) => Some(InputSource::New),
            SourceDraft::From(node) => self.read_output_source(node, value_type, reads),
            SourceDraft::Default(node) => {
                let value = self.bound_value(node, value_type, names, tables)?;
                let value = ValueRef::try_from(value).ok()?;

                if value == (ValueRef { source: ValueSource::Input, index }) {
                    self.sink.push(Diagnostic::new(
                        Code::InvalidValue,
                        &node.pointer,
                        "an input is not its own default",
                    ));
                    return None;
                }

                Some(InputSource::Default(value))
            }
        }
    }

    /// `{reads.quote.outputs.minOut}`: an output of a read, of the input's type.
    fn read_output_source(
        &mut self,
        node: &Node<'_>,
        value_type: ValueType,
        reads: &[ResolvedRead<'_>],
    ) -> Option<InputSource> {
        let found = self.read_output_reference(node, value_type, reads)?;

        Some(InputSource::From { read: found.read, output: found.output })
    }

    /// `{reads.quote.outputs.minOut}`: an output of a read, of type `value_type`.
    fn read_output_reference(
        &mut self,
        node: &Node<'_>,
        value_type: ValueType,
        reads: &[ResolvedRead<'_>],
    ) -> Option<ReadOutput> {
        let text = node.str(&mut self.sink)?;
        let parsed = text
            .strip_prefix("{reads.")
            .and_then(|rest| rest.strip_suffix('}'))
            .and_then(|rest| rest.split_once(".outputs."));
        let Some((read_name, output_name)) = parsed else {
            self.sink.push(
                Diagnostic::new(Code::BadTemplate, &node.pointer, format!("`{text}` names no read output"))
                    .help("name a read's output, such as `{reads.quote.outputs.minOut}`"),
            );
            return None;
        };

        let Some(position) = reads.iter().position(|read| read.name == read_name) else {
            self.sink.push(Diagnostic::new(Code::UnknownReference, &node.pointer, format!("no read `{read_name}`")));
            return None;
        };

        let interface = reads.get(position)?.interface;
        let output = interface.schema.outputs.iter().find(|output| output.name == output_name);
        let finding = match output {
            None => format!("`{}` has no output `{output_name}`", interface.id),
            Some(output) if output.shape.value_type != value_type => {
                format!("the output `{output_name}` is of another type than the value that it fills")
            }
            Some(_) => {
                let read = self.fit(position, &node.pointer)?;

                return Some(ReadOutput { read, output: self.pool.add(output_name.as_bytes()) });
            }
        };

        self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, finding));
        None
    }

    fn fit(&mut self, value: usize, pointer: &str) -> Option<u8> {
        crate::limits::fit_u8(value, pointer, "entries", &mut self.sink)
    }

    fn range(&mut self, first: usize, end: usize, pointer: &str) -> Option<sdp_intents_spec::wire::RangeV1> {
        match sdp_intents_spec::wire::RangeV1::try_new(first, end) {
            Ok(range) => Some(range),
            Err(_) => {
                crate::limits::check(&mut self.sink, pointer, "read inputs", end, usize::from(u8::MAX));
                None
            }
        }
    }
}
