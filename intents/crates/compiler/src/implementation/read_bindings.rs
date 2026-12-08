//! `"reads": { "quote": "chewing.glass/token2022.create.quote@^1" }`: the read implementation that
//! serves each read of the interface (`DESIGN.md`, 4.21). A read needs a binding when the catalog
//! holds two implementations of its read interface whose `applies` hints can both hold.

use sdp_intents_spec::wire::{AppliesV1, DocumentIdV1, DocumentRefV1, InterfaceReadV1, ReadBindingV1};
use sdp_intents_spec::{AppliesKind, Implementation, Interface};

use super::{Build, CompiledImplementation};
use crate::diagnostic::{Code, Diagnostic};
use crate::envelope::reported;
use crate::id::IdRange;
use crate::reader::Node;
use crate::resolve::read_implementation;
use crate::spans::escape_pointer;

/// A read of the interface, with its name.
struct InterfaceRead<'i> {
    name: String,
    read: &'i InterfaceReadV1,
}

impl Build<'_, '_> {
    /// Each binding names a read of `interface` and an implementation of that read's interface. A
    /// read that the object leaves out needs no binding unless two implementations can both serve it.
    /// A binding with a finding still names its read, so the read gets one finding.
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

        map.iter()
            .filter_map(|(name, value)| {
                let entry = Node { value, pointer: format!("{}/{}", node.pointer, escape_pointer(name)) };
                let Some(read) = reads.iter().find(|read| read.name == *name) else {
                    let finding = format!("the interface has no read `{name}`");
                    self.sink.push(Diagnostic::new(Code::UnknownReference, &entry.pointer, finding).at_key());
                    return None;
                };

                if let Some(binding) = self.binding(&entry, read) {
                    self.read_bindings.push(binding);
                }

                Some(name.clone())
            })
            .collect()
    }

    /// An implementation of the read's interface, at a version that the read accepts.
    fn binding(&mut self, node: &Node<'_>, read: &InterfaceRead<'_>) -> Option<ReadBindingV1> {
        let lowest = reported(IdRange::parse(node.str(self.sink)?), node, self.sink)?.lowest;
        let implementation = read_implementation(node, self.catalog, self.sink)?;

        if !serves(implementation, &read.read.interface.id) {
            let finding =
                format!("`{}` does not implement the interface of the read `{}`", implementation.id, read.name);
            self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, finding));
            return None;
        }

        Some(ReadBindingV1 {
            read: self.pool.add(read.name.as_bytes()),
            implementation: DocumentRefV1 {
                id: DocumentIdV1 { version: lowest, ..implementation.document_id },
                name: self.pool.add(implementation.id.name.as_bytes()),
            },
        })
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
    let implements = implementation.implements;

    implements.publisher == interface.publisher
        && implements.name_hash == interface.name_hash
        && implements.version.major == interface.version.major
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
            | (AppliesKind::InputAtMost, _) => false,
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

        let unknown_read = edit(&bound, r#"{ "quote":"#, r#"{ "price":"#);
        assert!(codes(&mut catalog, &unknown_read).contains(&Code::UnknownReference));
    }
}
