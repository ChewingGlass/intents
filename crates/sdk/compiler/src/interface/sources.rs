//! An interface's input sources (`DESIGN.md`, 4.21): the read interfaces that a client runs before it
//! plans, and for each input a read's output, a default, or a fresh key. An intent
//! output takes its output intent from a read's `intent` output, whose intent check names the rent payer.

use intents_spec::wire::DocumentIdV1;
use intents_spec::{BaseType, Index, InputSource, InputTable, Interface, ValueRef, ValueType};
use intents_spec::{DocumentRefV1, InterfaceReadV1, LiteralV1, OutputIntentSourceV1, ReadInputV1, SourcedInputV1};

use crate::catalog::Catalog;
use crate::diagnostic::{Code, Diagnostic};
use crate::interface::CompiledInterface;
use crate::read_inputs::{Binder, LiteralSink};
use crate::reader::{Node, Sink};
use crate::reference::{is_name, read_output_reference, NamedRead};
use crate::resolve::{read_interface, InterfaceMatch};
use crate::scope::Names;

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
    output: intents_spec::wire::Text,
    position_in_read: usize,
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
    pub(super) input_sources: Vec<SourcedInputV1>,
    pub(super) literals: Vec<LiteralV1>,
    pub(super) output_intent_sources: Vec<OutputIntentSourceV1>,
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
            if let Some(source) = self.input_source(draft, index, &resolved, names, &mut tables) {
                tables.input_sources.push(SourcedInputV1::new(index, source));
            }
        }

        for (draft, output) in outputs.iter().zip(0u8..) {
            let Some(from) = &draft.output_intent else { continue };

            if let Some(source) = self.output_intent_source(draft, output, from, &resolved) {
                tables.output_intent_sources.push(source);
            }
        }

        tables
    }

    /// An intent output's output intent is a read's `intent` output, which states the account that pays
    /// the output intent's rent in its intent check.
    fn output_intent_source(
        &mut self,
        draft: &OutputDraft<'_>,
        output: u8,
        from: &Node<'_>,
        reads: &[ResolvedRead<'_>],
    ) -> Option<OutputIntentSourceV1> {
        if draft.field.shape.value_type != (ValueType { base: BaseType::Intent, array: false }) {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &from.pointer,
                "only an `intent` output takes an output intent",
            ));
            return None;
        }

        let stated = ValueType { base: BaseType::StatedIntent, array: false };
        let intent = self.read_output_reference(from, stated, reads)?;
        let read = reads.get(usize::from(intent.read))?.interface;
        let checked = Interface::parse(&read.bytes).ok().and_then(|view| {
            view.intent_check(intents_spec::Index::new(u8::try_from(intent.position_in_read).ok()?)).ok().flatten()
        });

        if checked.is_none() {
            self.sink.push(
                Diagnostic::new(Code::InvalidValue, &from.pointer, "the read's `intent` output names no rent payer")
                    .help(format!("state `builds` and `rentPayer` on the output in `{}`", read.id)),
            );
            return None;
        }

        Some(OutputIntentSourceV1 { output: Index::new(output), read: Index::new(intent.read), intent: intent.output })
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
                let fields = &interface.interface.schema.inputs;
                let bound = self.binder(names, &mut tables.literals).read_inputs(&inputs, fields);
                tables.read_inputs.extend(bound);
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

    /// A read input or a default: an input of this interface, or a literal. A read input that the
    /// object leaves out is an option of the action, which takes the read interface's default.
    fn binder<'b>(&'b mut self, names: &'b Names<'_>, literals: &'b mut Vec<LiteralV1>) -> Binder<'b> {
        Binder {
            names,
            allowed: &[InputTable::Interface],
            pool: &mut self.pool,
            literals: LiteralSink { stater: intents_spec::Stater::Interface, table: literals, values: None },
            sink: &mut self.sink,
        }
    }

    fn input_source(
        &mut self,
        draft: &InputDraft<'_>,
        index: u8,
        reads: &[ResolvedRead<'_>],
        names: &Names<'_>,
        tables: &mut SourceTables,
    ) -> Option<InputSource> {
        let source = draft.source.as_ref()?;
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
            SourceDraft::New(_) => Some(InputSource::NEW),
            SourceDraft::From(node) => self.read_output_source(node, value_type, reads),
            SourceDraft::Default(node) => {
                let value = self.binder(names, &mut tables.literals).bound_value(node, value_type)?;

                if value == (ValueRef::Input(Index::new(index))) {
                    self.sink.push(Diagnostic::new(
                        Code::InvalidValue,
                        &node.pointer,
                        "an input is not its own default",
                    ));
                    return None;
                }

                Some(InputSource::default_value(value))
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

        Some(InputSource::read(intents_spec::Index::new(found.read), found.output))
    }

    /// `{reads.quote.outputs.minOut}`: an output of a read, of type `value_type`.
    fn read_output_reference(
        &mut self,
        node: &Node<'_>,
        value_type: ValueType,
        reads: &[ResolvedRead<'_>],
    ) -> Option<ReadOutput> {
        let named: Vec<NamedRead<'_>> =
            reads.iter().map(|read| NamedRead { name: &read.name, outputs: &read.interface.schema.outputs }).collect();
        let found = read_output_reference(node, value_type, &named, &mut self.sink)?;
        let read = self.fit(found.read, &node.pointer)?;

        Some(ReadOutput {
            read,
            output: self.pool.add(found.output.as_bytes()),
            position_in_read: found.position_in_read,
        })
    }

    fn fit(&mut self, value: usize, pointer: &str) -> Option<u8> {
        crate::limits::fit_u8(value, pointer, "entries", &mut self.sink)
    }

    fn range<M>(&mut self, first: usize, end: usize, pointer: &str) -> Option<intents_spec::Range<M>> {
        match intents_spec::Range::try_new(first, end) {
            Ok(range) => Some(range),
            Err(_) => {
                crate::limits::check(&mut self.sink, pointer, "read inputs", end, usize::from(u8::MAX));
                None
            }
        }
    }
}
