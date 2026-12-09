//! `"reads": { "quote": "chewing.glass/token2022.create.quote@^1" }`: the read implementation that
//! serves each read of the interface (`DESIGN.md`, 4.21). A read needs a binding when the catalog
//! holds two implementations of its read interface whose `applies` hints can both hold.
//!
//! From spec 1.14 a binding can be an object, `{ "implementation", "inputs" }`, that binds inputs of
//! the read implementation. A name that the interface does not declare, such as `route`, is a read
//! of the implementation's own, which binds every required input of its read interface too.

use sdp_intents_spec::wire::{
    AppliesV1, BindingInputV1, DocumentIdV1, DocumentRefV1, InterfaceReadV1, LiteralV1, ReadBindingV1, ValueRefV1,
};
use sdp_intents_spec::{AppliesKind, Implementation, Interface, ValueSource, ValueType};

use super::own_inputs::BoundRead;
use super::{Build, CompiledImplementation};
use crate::diagnostic::{Code, Diagnostic};
use crate::envelope::reported;
use crate::id::IdRange;
use crate::interface::CompiledInterface;
use crate::reader::Node;
use crate::reference::{is_name, parse_value, ValueText};
use crate::resolve::read_implementation;
use crate::scope::{Allowed, Field, Names};
use crate::spans::escape_pointer;

/// A read of the interface, with its name.
struct InterfaceRead<'i> {
    name: String,
    read: &'i InterfaceReadV1,
}

/// What a binding serves: a read of the interface, or a read of the implementation's own.
#[derive(Clone, Copy)]
enum Served<'r, 'i> {
    Interface(&'r InterfaceRead<'i>),
    Own,
}

/// The inputs that a binding can bind, and the ones that it must.
struct BindableInputs {
    allowed: Vec<Field>,
    required: Vec<String>,
}

impl<'c> Build<'c, '_> {
    /// Each binding names a read of `interface` or a read of the implementation's own, and an
    /// implementation of that read's interface. A read of the interface that the object leaves out
    /// needs no binding unless two implementations can both serve it. A binding with a finding still
    /// names its read, so the read gets one finding.
    pub(super) fn read_bindings_of(&mut self, node: Option<&Node<'_>>, interface: &[u8], pointer: &str) {
        let Ok(interface) = Interface::parse(interface) else { return };
        let reads = interface_reads(&interface);
        let bound: Vec<String> = match node {
            Some(node) => self.read_bound(node, &reads),
            None => Vec::new(),
        };

        for read in reads.iter().filter(|read| !bound.contains(&read.name)) {
            self.check_unbound(read, pointer);
        }
    }

    fn read_bound(&mut self, node: &Node<'_>, reads: &[InterfaceRead<'_>]) -> Vec<String> {
        let Some(map) = node.value.as_object() else {
            self.sink.push(Diagnostic::new(Code::WrongType, &node.pointer, "expected an object"));
            return Vec::new();
        };

        if self.schema.read && !map.is_empty() {
            let finding = "a read implementation binds no reads, so the reads stay one level deep";
            self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, finding));
            return Vec::new();
        }

        map.iter()
            .filter_map(|(name, value)| {
                let entry = Node { value, pointer: format!("{}/{}", node.pointer, escape_pointer(name)) };
                let served = match reads.iter().find(|read| read.name == *name) {
                    Some(read) => Served::Interface(read),
                    None if is_name(name) => Served::Own,
                    None => {
                        let finding = format!("`{name}` is not a read name: use letters, digits and `_`");
                        self.sink.push(Diagnostic::new(Code::InvalidValue, &entry.pointer, finding).at_key());
                        return None;
                    }
                };

                self.binding(&entry, name, served);

                Some(name.clone())
            })
            .collect()
    }

    /// An implementation of the read's interface, at a version that the read accepts, and the inputs
    /// that the binding binds.
    fn binding(&mut self, node: &Node<'_>, name: &str, served: Served<'_, '_>) -> Option<()> {
        let (range_node, inputs_node) = match node.value.is_object() {
            true => {
                let mut object = node.object(self.sink)?;
                let range = object.required("implementation", self.sink);
                let inputs = object.required("inputs", self.sink);
                object.finish(self.sink);

                (range?, Some(inputs?))
            }
            false => (Node { value: node.value, pointer: node.pointer.clone() }, None),
        };

        let lowest = reported(IdRange::parse(range_node.str(self.sink)?), &range_node, self.sink)?.lowest;
        let implementation = read_implementation(&range_node, self.catalog, self.sink)?;
        let read_interface = self.served_interface(&range_node, implementation, name, served)?;
        let bindable = bindable_inputs(implementation, read_interface, served);
        let binding = self.fit(self.read_bindings.len(), "read bindings")?;
        self.bind_inputs(inputs_node.as_ref(), binding, &bindable, &node.pointer);

        self.read_bindings.push(ReadBindingV1 {
            read: self.pool.add(name.as_bytes()),
            implementation: DocumentRefV1 {
                id: DocumentIdV1 { version: lowest, ..implementation.document_id },
                name: self.pool.add(implementation.id.name.as_bytes()),
            },
        });
        let own = matches!(served, Served::Own);
        let outputs = read_interface.schema.outputs.clone();
        self.bound_reads.push(BoundRead { name: name.to_owned(), outputs, own });

        Some(())
    }

    /// The read interface that the binding serves: the interface's read, or for a read of the
    /// implementation's own, the read interface that the read implementation implements.
    fn served_interface(
        &mut self,
        node: &Node<'_>,
        implementation: &CompiledImplementation,
        name: &str,
        served: Served<'_, '_>,
    ) -> Option<&'c CompiledInterface> {
        let wanted = match served {
            Served::Interface(read) => read.read.interface.id,
            Served::Own => implementation.implements,
        };
        let found = self.catalog.interfaces().filter(|interface| same_major(&interface.document_id, &wanted)).last();

        let finding = match (served, found) {
            (Served::Interface(_), _) if !serves(implementation, &wanted) => {
                format!("`{}` does not implement the interface of the read `{name}`", implementation.id)
            }
            (_, Some(interface)) if interface.schema.read => return Some(interface),
            (_, Some(interface)) => format!("`{}` is not a read interface", interface.id),
            (_, None) => format!("the catalog holds no interface that `{}` implements", implementation.id),
        };

        self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, finding));
        None
    }

    /// `{ "pool": "{inputs.pool}" }`. A binding of the interface's read binds only the read
    /// implementation's own inputs, because the interface binds the read interface's inputs.
    fn bind_inputs(&mut self, node: Option<&Node<'_>>, binding: u8, bindable: &BindableInputs, pointer: &str) {
        let map = node.and_then(|node| node.value.as_object());

        if let (Some(node), None) = (node, map) {
            self.sink.push(Diagnostic::new(Code::WrongType, &node.pointer, "expected an object"));
        }

        let map = map.cloned().unwrap_or_default();
        let missing = bindable.required.iter().filter(|name| !map.contains_key(*name));

        for name in missing {
            let finding = format!("the read needs its input `{name}` bound");
            self.sink.push(Diagnostic::new(Code::MissingKey, pointer, finding));
        }

        for (key, value) in &map {
            let parent = node.map_or(pointer, |node| node.pointer.as_str());
            let entry = Node { value, pointer: format!("{parent}/{}", escape_pointer(key)) };
            let Some(field) = bindable.allowed.iter().find(|field| field.name == *key) else {
                let finding = format!("the read implementation has no input `{key}` that this binding can bind");
                self.sink.push(Diagnostic::new(Code::UnknownReference, &entry.pointer, finding).at_key());
                continue;
            };

            if let Some(value) = self.bound_value(&entry, field.shape.value_type) {
                let name = self.pool.add(key.as_bytes());
                self.binding_inputs.push(BindingInputV1 { binding, name, value });
            }
        }
    }

    /// An input of the interface or of the implementation, of the same type, or a literal of that
    /// type.
    fn bound_value(&mut self, node: &Node<'_>, value_type: ValueType) -> Option<ValueRefV1> {
        let text = match node.value.as_str() {
            Some(text) => parse_value(text),
            None => Ok(ValueText::Literal(String::new())),
        };

        match text {
            Ok(ValueText::Reference(reference)) => {
                let names = Names::new(self.schema, &[], Allowed { payers: false, accounts: false, builder: false });
                let resolved = names.resolve(reference, &node.pointer, self.sink)?;
                let input = [ValueSource::Input, ValueSource::ImplementationInput]
                    .into_iter()
                    .any(|source| resolved.value.source == u8::from(source));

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
                let bytes = crate::borsh::encode(node, value_type, self.sink)?;
                let index = self.fit(self.literals.len(), "literals")?;
                self.literals.push(LiteralV1 { value_type: value_type.into(), bytes: self.pool.add(&bytes) });
                self.literal_values.push(None);

                Some(ValueRefV1 { source: ValueSource::Literal.into(), index })
            }
            Err(reason) => {
                self.sink.push(Diagnostic::new(Code::BadTemplate, &node.pointer, reason));
                None
            }
        }
    }

    /// Two implementations of the read's interface whose `applies` hints can both hold leave the
    /// client no way to pick, so the read needs a binding.
    fn check_unbound(&mut self, read: &InterfaceRead<'_>, pointer: &str) {
        let candidates: Vec<&CompiledImplementation> = self.latest_serving(&read.read.interface.id);
        let ambiguous = candidates.iter().enumerate().find_map(|(position, first)| {
            let second = candidates.iter().skip(position.saturating_add(1)).find(|second| !separated(first, second))?;
            Some((first, second))
        });
        let Some((first, second)) = ambiguous else { return };

        let finding =
            format!("`{}` and `{}` can both serve the read `{}`, so bind one", first.id, second.id, read.name);
        self.sink.push(
            Diagnostic::new(Code::MissingReadBinding, &format!("{pointer}/reads"), finding)
                .help(format!("add `\"reads\": {{ \"{}\": \"{}@^1\" }}`", read.name, first.id)),
        );
    }

    /// The highest version of each implementation in the catalog that serves `interface`.
    fn latest_serving(&self, interface: &DocumentIdV1) -> Vec<&'_ CompiledImplementation> {
        let serving: Vec<&CompiledImplementation> =
            self.catalog.implementations().filter(|implementation| serves(implementation, interface)).collect();

        serving
            .iter()
            .filter(|implementation| {
                !serving.iter().any(|other| other.id == implementation.id && other.version > implementation.version)
            })
            .copied()
            .collect()
    }
}

fn interface_reads<'i>(interface: &Interface<'i>) -> Vec<InterfaceRead<'i>> {
    let reads = interface.reads().unwrap_or_default();

    reads
        .iter()
        .filter_map(|read| {
            let name = std::str::from_utf8(interface.text(read.name).ok()?).ok()?;

            Some(InterfaceRead { name: name.to_owned(), read })
        })
        .collect()
}

/// Whether `implementation` implements the interface that `interface` names, in the same major.
fn serves(implementation: &CompiledImplementation, interface: &DocumentIdV1) -> bool {
    same_major(&implementation.implements, interface)
}

fn same_major(first: &DocumentIdV1, second: &DocumentIdV1) -> bool {
    first.publisher == second.publisher
        && first.name_hash == second.name_hash
        && first.version.major == second.version.major
}

/// The read implementation's own inputs, and for a read of the implementation's own also the
/// read interface's inputs, of which those that no client fills are required.
fn bindable_inputs(
    implementation: &CompiledImplementation,
    read_interface: &CompiledInterface,
    served: Served<'_, '_>,
) -> BindableInputs {
    let own = implementation.own_inputs().unwrap_or_default();

    match served {
        Served::Interface(_) => BindableInputs { allowed: own, required: Vec::new() },
        Served::Own => {
            let view = Interface::parse(&read_interface.bytes).ok();
            let filled = |index: usize| {
                let index = u8::try_from(index).ok();
                view.as_ref().zip(index).is_some_and(|(view, index)| view.input_source(index).ok().flatten().is_some())
            };
            let required = read_interface
                .schema
                .inputs
                .iter()
                .enumerate()
                .filter(|(index, field)| !field.shape.optional && !filled(*index))
                .map(|(_, field)| field.name.clone())
                .collect();
            let allowed = read_interface.schema.inputs.iter().cloned().chain(own).collect();

            BindableInputs { allowed, required }
        }
    }
}

/// Whether some hint of `first` and some hint of `second` cannot both hold for one set of inputs.
fn separated(first: &CompiledImplementation, second: &CompiledImplementation) -> bool {
    let (Ok(first), Ok(second)) = (Implementation::parse(&first.bytes), Implementation::parse(&second.bytes)) else {
        return false;
    };
    let hints = |view: &Implementation<'_>| -> Vec<Hint> {
        let addresses = view.addresses().unwrap_or_default();
        view.applies().unwrap_or_default().iter().filter_map(|applies| Hint::of(applies, addresses)).collect()
    };
    let second_hints = hints(&second);

    hints(&first).iter().any(|hint| second_hints.iter().any(|other| hint.excludes(other)))
}

/// An `applies` hint with its address resolved.
struct Hint {
    value: (u8, u8),
    kind: AppliesKind,
    address: Option<sdp_intents_spec::Address>,
    discriminator: Vec<u8>,
    bound: u64,
    extension: u16,
}

impl Hint {
    fn of(applies: &AppliesV1, addresses: &[sdp_intents_spec::Address]) -> Option<Self> {
        let length = usize::from(applies.discriminator_len);

        Some(Self {
            value: (applies.value.source, applies.value.index),
            kind: AppliesKind::try_from(applies.kind).ok()?,
            address: addresses.get(usize::from(applies.owner)).copied(),
            discriminator: applies.discriminator.get(..length)?.to_vec(),
            bound: applies.bound(),
            extension: applies.extension(),
        })
    }

    fn excludes(&self, other: &Self) -> bool {
        if self.value != other.value {
            return false;
        }

        match (self.kind, other.kind) {
            (AppliesKind::InputEquals, AppliesKind::InputEquals) => self.address != other.address,
            (AppliesKind::InputEquals, AppliesKind::InputNotEquals)
            | (AppliesKind::InputNotEquals, AppliesKind::InputEquals) => self.address == other.address,
            (AppliesKind::InputAtLeast, AppliesKind::InputAtMost) => self.bound > other.bound,
            (AppliesKind::InputAtMost, AppliesKind::InputAtLeast) => self.bound < other.bound,
            (AppliesKind::InputPresent, AppliesKind::InputAbsent)
            | (AppliesKind::InputAbsent, AppliesKind::InputPresent)
            | (AppliesKind::InputEquals, AppliesKind::InputAbsent)
            | (AppliesKind::InputAbsent, AppliesKind::InputEquals) => true,
            (AppliesKind::Owner, AppliesKind::Owner) => {
                let shared = self.discriminator.len().min(other.discriminator.len());
                self.address != other.address || self.discriminator.get(..shared) != other.discriminator.get(..shared)
            }
            (AppliesKind::HasExtension, AppliesKind::LacksExtension)
            | (AppliesKind::LacksExtension, AppliesKind::HasExtension) => {
                self.address != other.address || self.extension == other.extension
            }
            (AppliesKind::HasExtension | AppliesKind::LacksExtension, AppliesKind::Owner) => {
                self.address != other.address
            }
            (AppliesKind::Owner, AppliesKind::HasExtension | AppliesKind::LacksExtension) => {
                self.address != other.address
            }
            (AppliesKind::HasExtension, _)
            | (AppliesKind::LacksExtension, _)
            | (AppliesKind::Owner, _)
            | (AppliesKind::InputPresent, _)
            | (AppliesKind::InputAbsent, _)
            | (AppliesKind::InputEquals, _)
            | (AppliesKind::InputNotEquals, _)
            | (AppliesKind::InputAtLeast, _)
            | (AppliesKind::InputAtMost, _)
            | (AppliesKind::OptionEquals, _) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::diagnostic::Code;
    use crate::test_support::{edit, publishers, with_reads};
    use crate::Catalog;

    const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass");

    fn definition(path: &str) -> String {
        std::fs::read_to_string(format!("{ROOT}/{path}.json")).unwrap()
    }

    /// `token.create` and the quote implementations at `quotes`.
    fn catalog(quotes: &[&str]) -> Catalog {
        let mut catalog = with_reads(publishers());
        catalog.compile_interface(&definition("interfaces/token/create")).unwrap();
        for quote in quotes {
            catalog.compile_implementation(&definition(quote)).unwrap();
        }

        catalog
    }

    const SPL_QUOTE: &str = "implementations/splToken/create/quote";
    const TOKEN_2022_QUOTE: &str = "implementations/token2022/create/quote";
    const BINDING: &str = r#""reads": { "quote": "chewing.glass/splToken.create.quote@^1.0.1" },"#;

    fn codes(catalog: &mut Catalog, text: &str) -> Vec<Code> {
        catalog.compile_implementation(text).err().map(|report| report.codes()).unwrap_or_default()
    }

    #[test]
    fn a_read_that_two_implementations_can_serve_needs_a_binding() {
        let unbound = edit(&definition("implementations/splToken/create"), BINDING, "");
        let unbound = unbound.replace("sdp-intents@1.7", "sdp-intents@1.0");

        assert_eq!(codes(&mut catalog(&[SPL_QUOTE, TOKEN_2022_QUOTE]), &unbound), [Code::MissingReadBinding]);
        assert_eq!(codes(&mut catalog(&[SPL_QUOTE]), &unbound), []);
    }

    #[test]
    fn a_binding_names_an_implementation_of_the_read_interface() {
        let bound = definition("implementations/splToken/create");
        let mut catalog = catalog(&[SPL_QUOTE, TOKEN_2022_QUOTE]);
        assert_eq!(codes(&mut catalog, &bound), []);

        let other = edit(&bound, "splToken.create.quote@^1.0.1", "token2022.create@^3");
        catalog.compile_implementation(&definition("implementations/token2022/create")).unwrap();
        assert_eq!(codes(&mut catalog, &other).first(), Some(&Code::InvalidValue));
        assert!(!codes(&mut catalog, &other).contains(&Code::MissingReadBinding));

        let own_read = edit(&bound, r#"{ "quote":"#, r#"{ "price":"#);
        assert!(codes(&mut catalog, &own_read).contains(&Code::MissingKey));
    }
}
