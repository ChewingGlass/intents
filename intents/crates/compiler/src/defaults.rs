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
            | ValueSource::StepOutput
            | ValueSource::StepFact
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

    const OWNER_SET: &str = include_str!("../../../definitions/bunker/interfaces/owner/set.json");
    const OWNER_SET_ED25519: &str =
        include_str!("../../../definitions/bunker/implementations/bunker/owner/set/ed25519.json");
    const VAULT: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
    const OWNER: &str = "9aBcGQ7GmCAqXyJTHWqqMtDGvmx6GDDa4AmBfDNwzVuL";
    const MAX_RENT: u8 = 1;

    fn catalog(interface: &str, implementation: &str) -> Catalog {
        let mut catalog = Catalog::default().with_publisher("bunker", Address([8; 32]));
        catalog.compile_interface(interface).unwrap();
        catalog.compile_implementation(implementation).unwrap();

        catalog
    }

    fn owner_set(inputs: &str) -> String {
        format!(
            r#"{{ "spec": "sdp-intents@1.0", "kind": "intent", "interface": "bunker/owner.set@^1",
                "implementation": "bunker/bunker.owner.set.ed25519@^1", "inputs": {{ {inputs} }} }}"#
        )
    }

    fn max_rent(inputs: &str, catalog: &Catalog) -> Vec<u8> {
        let bytes = compile_intent(&owner_set(inputs), catalog).unwrap().bytes;

        Intent::parse(&bytes).unwrap().input(MAX_RENT).unwrap().to_vec()
    }

    #[test]
    fn an_omitted_input_takes_its_default() {
        let catalog = catalog(OWNER_SET, OWNER_SET_ED25519);
        let inputs = format!(r#""vault": "{VAULT}", "owner": "{OWNER}""#);

        assert_eq!(max_rent(&inputs, &catalog), 2_000_000u64.to_le_bytes());
    }

    #[test]
    fn a_stated_input_overrides_its_default() {
        let catalog = catalog(OWNER_SET, OWNER_SET_ED25519);
        let inputs = format!(r#""vault": "{VAULT}", "owner": "{OWNER}", "maxRent": "5""#);

        assert_eq!(max_rent(&inputs, &catalog), 5u64.to_le_bytes());
    }

    #[test]
    fn an_omitted_input_without_a_default_is_missing() {
        let catalog = catalog(OWNER_SET, OWNER_SET_ED25519);
        let report = compile_intent(&owner_set(&format!(r#""vault": "{VAULT}""#)), &catalog).unwrap_err();

        assert_eq!(report.codes(), [Code::MissingKey]);
        assert_eq!(report.diagnostics[0].message, "missing the input `owner`");
    }

    /// The signer reads every value, so a default that the message does not print does not apply.
    #[test]
    fn a_default_that_the_message_does_not_print_is_missing() {
        let interface = edit(OWNER_SET, r#""default": "2000000""#, r#""default": "2000000", "affects": false"#);
        let implementation = edit(OWNER_SET_ED25519, ", pay at most {inputs.maxRent} SOL of rent", "");
        let catalog = catalog(&interface, &implementation);
        let report =
            compile_intent(&owner_set(&format!(r#""vault": "{VAULT}", "owner": "{OWNER}""#)), &catalog).unwrap_err();

        assert_eq!(report.codes(), [Code::MissingKey]);
        assert_eq!(report.diagnostics[0].message, "missing the input `maxRent`");
        assert!(report.diagnostics[0].help.as_deref().is_some_and(|help| help.contains("does not print")));
    }

    /// An optional input that names another input as its default takes that input's value when the
    /// intent leaves it out, and stays absent when the intent states `null`.
    #[test]
    fn an_optional_input_takes_another_inputs_value() {
        let interface = edit(
            OWNER_SET,
            r#"{ "name": "owner", "type": "address" }"#,
            r#"{ "name": "owner", "type": "address" },
    { "name": "backup", "type": "address", "optional": true, "default": "{inputs.owner}" }"#,
        );
        let implementation = edit(
            OWNER_SET_ED25519,
            " to Ed25519 key {inputs.owner}",
            " to Ed25519 key {inputs.owner} with backup {inputs.backup}",
        );
        let catalog = catalog(&interface, &implementation);
        let backup = |inputs: &str| {
            let bytes = compile_intent(&owner_set(inputs), &catalog).unwrap().bytes;

            Intent::parse(&bytes).unwrap().input(3).unwrap().to_vec()
        };
        let owner = bs58::decode(OWNER).into_vec().unwrap();

        assert_eq!(backup(&format!(r#""vault": "{VAULT}", "owner": "{OWNER}""#)), [&[1], &owner[..]].concat());
        assert_eq!(backup(&format!(r#""vault": "{VAULT}", "owner": "{OWNER}", "backup": null"#)), [0]);
    }
}
