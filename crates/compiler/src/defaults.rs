//! The value of an input that an intent leaves out: the interface's `default` (`DESIGN.md`, 4.21).
//! A default fills an input only when the signer reads the value. So the implementation's message
//! prints the input, or the interface is a read, which no one signs. An input that states `null`
//! is absent, and takes no default.

use sdp_intents_spec::{BaseType, Implementation, InputSource, Interface, Placeholder, Template, ValueSource};

use crate::scope::Field;

/// An input as the intent states it, before the defaults fill the inputs that it leaves out.
pub(crate) enum StatedInput {
    /// The input's borsh, with the tag of an optional input.
    Stated(Vec<u8>),
    Omitted,
    /// The value does not compile, and the sink holds the reason.
    Invalid,
}

pub(crate) struct Defaults<'d> {
    interface: Interface<'d>,
    message: Template<'d>,
    fields: &'d [Field],
    stated: &'d [StatedInput],
}

impl<'d> Defaults<'d> {
    /// `None` when a document does not parse, and then no default applies.
    pub(crate) fn new(
        interface: &'d [u8],
        implementation: &'d [u8],
        fields: &'d [Field],
        stated: &'d [StatedInput],
    ) -> Option<Self> {
        let interface = Interface::parse(interface).ok()?;
        let message = Implementation::parse(implementation).ok()?.message().ok()?;

        Some(Self { interface, message, fields, stated })
    }

    /// The borsh of omitted input `index` from its default, or `None` when no default applies or the
    /// default names an absent input.
    pub(crate) fn fill(&self, index: u8) -> Option<Vec<u8>> {
        let field = self.fields.get(usize::from(index))?;
        let payload = self.default_payload(index, self.fields.len())?;

        Some(match carries_tag(field) {
            true => [&[1], &payload[..]].concat(),
            false => payload,
        })
    }

    /// The input has a default, but the signer does not read the input, so the intent states it.
    pub(crate) fn has_unprinted_default(&self, index: u8) -> bool {
        matches!(self.interface.input_source(index), Ok(Some(InputSource::Default(_)))) && !self.signer_reads(index)
    }

    fn signer_reads(&self, index: u8) -> bool {
        self.interface.is_read()
            || self.message.placeholders().any(|placeholder| placeholder == Ok(Placeholder::Input(index)))
    }

    /// `depth` bounds a chain of defaults that name other defaults, so a cycle ends.
    fn default_payload(&self, index: u8, depth: usize) -> Option<Vec<u8>> {
        let depth = depth.checked_sub(1)?;
        let Ok(Some(InputSource::Default(value))) = self.interface.input_source(index) else { return None };

        if !self.signer_reads(index) {
            return None;
        }

        match value.source {
            ValueSource::Literal => {
                let literal = self.interface.literals().ok()?.get(usize::from(value.index))?;
                self.interface.text(literal.bytes).ok().map(<[u8]>::to_vec)
            }
            ValueSource::Input => self.payload(value.index, depth),
            ValueSource::None
            | ValueSource::Output
            | ValueSource::Payer
            | ValueSource::Account
            | ValueSource::Address
            | ValueSource::Bumps
            | ValueSource::IntentInterface
            | ValueSource::IntentImplementation
            | ValueSource::ImplementationInput
            | ValueSource::StatedBuild => None,
        }
    }

    /// The borsh of input `index` without an optional tag, or `None` when the input is absent.
    fn payload(&self, index: u8, depth: usize) -> Option<Vec<u8>> {
        let field = self.fields.get(usize::from(index))?;

        match self.stated.get(usize::from(index))? {
            StatedInput::Stated(bytes) if carries_tag(field) => match bytes.split_first() {
                Some((1, payload)) => Some(payload.to_vec()),
                Some(_) | None => None,
            },
            StatedInput::Stated(bytes) => Some(bytes.clone()),
            StatedInput::Omitted => self.default_payload(index, depth),
            StatedInput::Invalid => None,
        }
    }
}

/// An optional input's borsh starts with its tag. A stated intent's borsh starts with its length.
fn carries_tag(field: &Field) -> bool {
    field.shape.optional && field.shape.value_type.base != BaseType::StatedIntent
}

#[cfg(test)]
mod tests {
    use sdp_intents_spec::{Address, Intent};

    use crate::diagnostic::Code;
    use crate::intent::compile_intent;
    use crate::test_support::edit;
    use crate::Catalog;

    const PROPOSE: &str = include_str!("../../../definitions/bunker/interfaces/owner/propose.json");
    const PROPOSE_IMPLEMENTATION: &str =
        include_str!("../../../definitions/bunker/implementations/bunker/owner/propose.json");
    const VAULT: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
    const OWNER: &str = "9aBcGQ7GmCAqXyJTHWqqMtDGvmx6GDDa4AmBfDNwzVuL";
    const OWNER_KIND: u8 = 2;
    const EXPIRES_AT: &str = r#""expiresAt": "1797000000""#;

    fn catalog(interface: &str, implementation: &str) -> Catalog {
        let mut catalog = Catalog::default().with_publisher("bunker", Address([8; 32]));
        catalog.compile_interface(interface).unwrap();
        catalog.compile_implementation(implementation).unwrap();

        catalog
    }

    fn propose(inputs: &str) -> String {
        format!(
            r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "bunker/owner.propose@^1",
                "implementation": "bunker/bunker.owner.propose@^1", "inputs": {{ {inputs}, {EXPIRES_AT} }} }}"#
        )
    }

    fn owner_kind(inputs: &str, catalog: &Catalog) -> Vec<u8> {
        let bytes = compile_intent(&propose(inputs), catalog).unwrap().bytes;

        Intent::parse(&bytes).unwrap().input(OWNER_KIND).unwrap().to_vec()
    }

    #[test]
    fn an_omitted_input_takes_its_default() {
        let catalog = catalog(PROPOSE, PROPOSE_IMPLEMENTATION);
        let inputs = format!(r#""vault": "{VAULT}", "owner": "{OWNER}""#);

        assert_eq!(owner_kind(&inputs, &catalog), [0]);
    }

    #[test]
    fn a_stated_input_overrides_its_default() {
        let catalog = catalog(PROPOSE, PROPOSE_IMPLEMENTATION);
        let inputs = format!(r#""vault": "{VAULT}", "owner": "{OWNER}", "ownerKind": "1""#);

        assert_eq!(owner_kind(&inputs, &catalog), [1]);
    }

    #[test]
    fn an_omitted_input_without_a_default_is_missing() {
        let catalog = catalog(PROPOSE, PROPOSE_IMPLEMENTATION);
        let report = compile_intent(&propose(&format!(r#""vault": "{VAULT}""#)), &catalog).unwrap_err();

        assert_eq!(report.codes(), [Code::MissingKey]);
        assert_eq!(report.diagnostics[0].message, "missing the input `owner`");
    }

    /// The signer reads every value, so a default that the message does not print does not apply.
    #[test]
    fn a_default_that_the_message_does_not_print_is_missing() {
        let interface = edit(PROPOSE, r#""default": "0""#, r#""default": "0", "affects": false"#);
        let implementation =
            edit(PROPOSE_IMPLEMENTATION, " of owner kind {inputs.ownerKind} (0 is Ed25519, 1 is ML-DSA-44)", "");
        let catalog = catalog(&interface, &implementation);
        let report =
            compile_intent(&propose(&format!(r#""vault": "{VAULT}", "owner": "{OWNER}""#)), &catalog).unwrap_err();

        assert_eq!(report.codes(), [Code::MissingKey]);
        assert_eq!(report.diagnostics[0].message, "missing the input `ownerKind`");
        assert!(report.diagnostics[0].help.as_deref().is_some_and(|help| help.contains("does not print")));
    }

    /// An optional input that names another input as its default takes that input's value when the
    /// intent leaves it out, and stays absent when the intent states `null`.
    #[test]
    fn an_optional_input_takes_another_inputs_value() {
        let interface = edit(
            PROPOSE,
            r#"{ "name": "owner", "type": "address" }"#,
            r#"{ "name": "owner", "type": "address" },
    { "name": "backup", "type": "address", "optional": true, "default": "{inputs.owner}" }"#,
        );
        let implementation = edit(
            PROPOSE_IMPLEMENTATION,
            "propose key {inputs.owner}",
            "propose key {inputs.owner} with backup {inputs.backup}",
        );
        let catalog = catalog(&interface, &implementation);
        let backup = |inputs: &str| {
            let bytes = compile_intent(&propose(inputs), &catalog).unwrap().bytes;

            Intent::parse(&bytes).unwrap().input(2).unwrap().to_vec()
        };
        let owner = bs58::decode(OWNER).into_vec().unwrap();

        assert_eq!(backup(&format!(r#""vault": "{VAULT}", "owner": "{OWNER}""#)), [&[1], &owner[..]].concat());
        assert_eq!(backup(&format!(r#""vault": "{VAULT}", "owner": "{OWNER}", "backup": null"#)), [0]);
    }
}
