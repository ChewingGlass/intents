//! Names in place of positions: a `ValueRef` becomes `{inputs.amount}`, and a compiled template
//! becomes the template that JSON writes.

use intents_spec::wire::{Accounts, Addresses, ImplementationAddresses};
use intents_spec::Index;
use intents_spec::InputV1;
use intents_spec::{Address, Implementation, Interface, Placeholder, SpecError, Template, TemplatePart, ValueRef};

use super::json::utf8;
use super::DecompileError;
use crate::encoding::base58;
use crate::reference::is_name;

const PAYERS: [&str; 2] = ["fee", "rent"];

/// The addresses table of the document that the names were read from. An entry names only the
/// addresses of its own document.
#[derive(Clone, Copy, Debug)]
pub(super) enum AddressTable<'d> {
    Interface(&'d [Address]),
    Implementation(&'d [Address]),
}

/// The names that a reference in one document can resolve to.
pub(super) struct Names<'d> {
    pub(super) inputs: Vec<String>,
    /// The implementation's own inputs, which JSON also names `{inputs.<name>}`.
    pub(super) implementation_inputs: Vec<String>,
    pub(super) outputs: Vec<String>,
    pub(super) landed: Vec<String>,
    pub(super) accounts: Vec<String>,
    pub(super) addresses: AddressTable<'d>,
}

impl<'d> Names<'d> {
    pub(super) fn new(
        interface: &Interface<'_>,
        accounts: Vec<String>,
        addresses: AddressTable<'d>,
    ) -> Result<Self, DecompileError> {
        let text = |name| interface.text(name).map_err(DecompileError::from).and_then(utf8).map(str::to_owned);

        Ok(Self {
            inputs: interface.inputs()?.iter().map(|input| text(input.name)).collect::<Result<_, _>>()?,
            implementation_inputs: Vec::new(),
            outputs: interface.outputs()?.iter().map(|output| text(output.name)).collect::<Result<_, _>>()?,
            landed: interface.landed_outputs()?.iter().map(|output| text(output.name)).collect::<Result<_, _>>()?,
            accounts,
            addresses,
        })
    }

    /// The names with the inputs that `implementation` declares.
    pub(super) fn with_implementation(self, implementation: &Implementation<'_>) -> Result<Self, DecompileError> {
        let inputs = implementation.implementation_inputs()?.iter();
        let text = |input: &InputV1| implementation.text(input.name).map_err(DecompileError::from).and_then(utf8);
        let implementation_inputs = inputs.map(|input| text(input).map(str::to_owned)).collect::<Result<_, _>>()?;

        Ok(Self { implementation_inputs, ..self })
    }

    /// A reference such as `{inputs.amount}`. An address or a literal has no reference.
    pub(super) fn reference(&self, value: ValueRef) -> Result<String, DecompileError> {
        let part = |input: u8, part: &str| {
            let name = scoped("inputs", &self.inputs, input)?;

            Ok(format!("{}.{part}}}", name.trim_end_matches('}')))
        };

        match value {
            ValueRef::Input(input) => scoped("inputs", &self.inputs, input.into()),
            ValueRef::ImplementationInput(input) => scoped("inputs", &self.implementation_inputs, input.into()),
            ValueRef::IntentInterface(input) => part(input.into(), "interface"),
            ValueRef::IntentImplementation(input) => part(input.into(), "implementation"),
            ValueRef::Output(output) => scoped("outputs", &self.outputs, output.into()),
            ValueRef::Account(account) => scoped("accounts", &self.accounts, account.into()),
            ValueRef::Payer(role) => PAYERS
                .get(usize::from(role.index()))
                .map(|payer| format!("{{payers.{payer}}}"))
                .ok_or(DecompileError::Spec(SpecError::BadIndex)),
            ValueRef::Bumps(_) => Ok("{builder.bumps}".to_owned()),
            ValueRef::StatedBuild(_) => Ok("{builder.intent}".to_owned()),
            ValueRef::Address(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::None(_) => {
                Err(DecompileError::Unrepresentable("an address, a literal, or nothing where a reference must be"))
            }
        }
    }

    /// A reference, or the base58 text of an address.
    pub(super) fn value(&self, value: ValueRef) -> Result<String, DecompileError> {
        match value {
            ValueRef::Address(address) => self.interface_address(address),
            ValueRef::ImplementationAddress(address) => self.address(address),
            ValueRef::None(_)
            | ValueRef::Input(_)
            | ValueRef::Output(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::IntentInterface(_)
            | ValueRef::IntentImplementation(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::StatedBuild(_) => self.reference(value),
        }
    }

    /// An address of the implementation. The names of an interface have none.
    pub(super) fn address(&self, index: Index<ImplementationAddresses>) -> Result<String, DecompileError> {
        self.implementation_addresses()?.get(usize::from(index)).map(base58).ok_or(SpecError::BadIndex.into())
    }

    /// An address of the interface. The names of an implementation have none.
    fn interface_address(&self, index: Index<Addresses>) -> Result<String, DecompileError> {
        let AddressTable::Interface(addresses) = self.addresses else { return Err(SpecError::BadIndex.into()) };

        addresses.get(usize::from(index)).map(base58).ok_or(SpecError::BadIndex.into())
    }

    pub(super) fn implementation_addresses(&self) -> Result<&'d [Address], DecompileError> {
        match self.addresses {
            AddressTable::Implementation(addresses) => Ok(addresses),
            AddressTable::Interface(_) => Err(SpecError::BadIndex.into()),
        }
    }

    /// The address that `bytes` spell, when the document names that address elsewhere.
    pub(super) fn named_address(&self, bytes: &[u8]) -> Option<String> {
        let (AddressTable::Interface(addresses) | AddressTable::Implementation(addresses)) = self.addresses;

        addresses.iter().find(|address| address.0.as_slice() == bytes).map(base58)
    }

    /// An account's name, as an instruction's account list or an output binding writes it.
    pub(super) fn account(&self, index: Index<Accounts>) -> Result<&str, DecompileError> {
        unique_name(&self.accounts, u8::from(index))
    }

    /// `{accounts.vault}`.
    pub(super) fn account_reference(&self, index: Index<Accounts>) -> Result<String, DecompileError> {
        scoped("accounts", &self.accounts, u8::from(index))
    }

    pub(super) fn output(&self, index: u8) -> Result<&str, DecompileError> {
        unique_name(&self.outputs, index)
    }

    /// Turns `{i3}` back into `{inputs.amount}`. The compiler writes literal braces as `{{` and `}}`,
    /// and a template keeps them so.
    pub(super) fn template(&self, template: Template<'_>) -> Result<String, DecompileError> {
        template.parts().try_fold(String::with_capacity(template.as_bytes().len()), |mut text, part| {
            match part.map_err(|_| DecompileError::BadTemplate)? {
                TemplatePart::Literal(literal) => text.push_str(literal),
                TemplatePart::Brace(brace) => text.extend([brace, brace]),
                TemplatePart::Placeholder(placeholder) => text.push_str(&self.placeholder(placeholder)?),
                TemplatePart::OptionalStart => text.push('['),
                TemplatePart::OptionalEnd => text.push(']'),
            }

            Ok(text)
        })
    }

    /// `{e.<path>}` is a field of a condition's event, and `{l3}` is landed output 3.
    fn placeholder(&self, placeholder: Placeholder<'_>) -> Result<String, DecompileError> {
        match (placeholder, placeholder.value()) {
            (Placeholder::Event(path), _) => Ok(format!("{{event.{path}}}")),
            (Placeholder::Landed(index), _) => scoped("landed", &self.landed, u8::from(index)),
            (_, Some(value)) => self.reference(value),
            (_, None) => Err(DecompileError::Spec(SpecError::BadIndex)),
        }
    }
}

/// A reference resolves a name to its first entry, so a name that an earlier entry also uses
/// cannot name this entry.
fn unique_name(names: &[String], index: u8) -> Result<&str, DecompileError> {
    let position = usize::from(index);
    let name = names.get(position).ok_or(DecompileError::Spec(SpecError::BadIndex))?;

    if names.iter().position(|known| known == name) != Some(position) {
        return Err(DecompileError::Unrepresentable("a reference to a name that an earlier entry also uses"));
    }

    Ok(name)
}

fn scoped(scope: &str, names: &[String], index: u8) -> Result<String, DecompileError> {
    let name = unique_name(names, index)?;

    if !is_name(name) {
        return Err(DecompileError::Unrepresentable(
            "a reference to a name that is empty or has a character other than a letter, a digit, or `_`",
        ));
    }

    Ok(format!("{{{scope}.{name}}}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use intents_spec::TemplateScope;

    impl Names<'_> {
        fn text(&self, bytes: &[u8]) -> Result<String, DecompileError> {
            self.template(Template::parse(bytes, TemplateScope::OUTCOME).map_err(|_| DecompileError::BadTemplate)?)
        }
    }

    fn names(accounts: &[&str]) -> Names<'static> {
        Names {
            inputs: vec!["amount".to_owned()],
            implementation_inputs: vec!["pool".to_owned()],
            outputs: Vec::new(),
            landed: vec!["paid".to_owned()],
            accounts: accounts.iter().map(|name| (*name).to_owned()).collect(),
            addresses: AddressTable::Implementation(&[]),
        }
    }

    #[test]
    fn a_template_gets_its_names_and_keeps_its_escapes() {
        let names = names(&["vault"]);

        assert_eq!(names.text(b"{{x}} {i0}").unwrap(), "{{x}} {inputs.amount}");
        assert_eq!(names.text(b"{p1}").unwrap(), "{payers.rent}");
        assert_eq!(names.text(b"in {x0}").unwrap(), "in {inputs.pool}");
        assert_eq!(names.text(b"[[x]][; memo {i0}]").unwrap(), "[[x]][; memo {inputs.amount}]");
        assert_eq!(names.text(b"{e.amounts.shares} {l0}").unwrap(), "{event.amounts.shares} {landed.paid}");
    }

    #[test]
    fn refuses_a_placeholder_that_templates_do_not_have() {
        let names = names(&[]);

        assert_eq!(names.text(b"{y0}"), Err(DecompileError::BadTemplate));
        assert_eq!(names.text(b"{i01}"), Err(DecompileError::BadTemplate));
        assert_eq!(names.text(b"a } b"), Err(DecompileError::BadTemplate));
        assert_eq!(names.text(b"{i0"), Err(DecompileError::BadTemplate));
        assert_eq!(names.text(b"{i1}"), Err(DecompileError::Spec(SpecError::BadIndex)));
    }

    #[test]
    fn refuses_a_reference_that_resolves_to_an_earlier_entry() {
        let names = names(&["vault", "vault", "my-vault", ""]);

        assert_eq!(names.account_reference(Index::new(0)), Ok("{accounts.vault}".to_owned()));
        assert!(matches!(names.account_reference(Index::new(1)), Err(DecompileError::Unrepresentable(_))));
        assert!(matches!(names.account_reference(Index::new(2)), Err(DecompileError::Unrepresentable(_))));
        assert!(matches!(names.account_reference(Index::new(3)), Err(DecompileError::Unrepresentable(_))));
        assert_eq!(names.account(Index::new(2)), Ok("my-vault"));
    }

    #[test]
    fn an_address_reads_the_table_of_its_own_document() {
        let addresses = [Address([1; 32]), Address([2; 32])];
        let implementation = Names { addresses: AddressTable::Implementation(&addresses), ..names(&[]) };
        let interface = Names { addresses: AddressTable::Interface(&addresses), ..names(&[]) };
        let second = base58(&addresses[1]);

        assert_eq!(implementation.value(ValueRef::ImplementationAddress(Index::new(1))), Ok(second.clone()));
        assert_eq!(interface.value(ValueRef::Address(Index::new(1))), Ok(second));
        assert_eq!(implementation.value(ValueRef::Address(Index::new(1))), Err(SpecError::BadIndex.into()));
        assert_eq!(interface.value(ValueRef::ImplementationAddress(Index::new(1))), Err(SpecError::BadIndex.into()));
    }
}
