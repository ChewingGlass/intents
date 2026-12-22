//! The value of an input that an intent leaves out: the interface's `default` (`DESIGN.md`, 4.21).
//! A default fills an input only when the signer reads the value. So the implementation's message
//! prints the input, or the interface is a read, which no one signs. An input that states `null`
//! is absent, and takes no default.

use intents_spec::{BaseType, Implementation, InputSource, Interface, Placeholder, Template, ValueRef};

use crate::scope::Field;

/// An input as the intent states it, before the defaults fill the inputs that it leaves out.
pub(crate) enum StatedInput {
    /// The input's borsh, with the tag of an optional input.
    Stated(Vec<u8>),
    /// An earlier intent fills the input, so no default can read its value.
    Chained,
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
        matches!(self.interface.input_source(intents_spec::Index::new(index)), Ok(Some(InputSource::Default { .. })))
            && !self.signer_reads(index)
    }

    fn signer_reads(&self, index: u8) -> bool {
        self.interface.is_read()
            || self
                .message
                .placeholders()
                .any(|placeholder| placeholder == Ok(Placeholder::Input(intents_spec::Index::new(index))))
    }

    /// `depth` bounds a chain of defaults that name other defaults, so a cycle ends.
    fn default_payload(&self, index: u8, depth: usize) -> Option<Vec<u8>> {
        let depth = depth.checked_sub(1)?;
        let Ok(Some(InputSource::Default { value, .. })) = self.interface.input_source(intents_spec::Index::new(index))
        else {
            return None;
        };

        if !self.signer_reads(index) {
            return None;
        }

        match value {
            ValueRef::Literal(literal) => {
                let literal = self.interface.entry(literal).ok()?;
                self.interface.text(literal.bytes).ok().map(<[u8]>::to_vec)
            }
            ValueRef::Input(input) => self.payload(u8::from(input), depth),
            ValueRef::None(_)
            | ValueRef::Output(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Address(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::NestedCall(_) => None,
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
            StatedInput::Chained | StatedInput::Invalid => None,
        }
    }
}

/// An optional input's borsh starts with its tag. A stated intent's borsh starts with its length.
fn carries_tag(field: &Field) -> bool {
    field.shape.optional && field.shape.value_type.base != BaseType::StatedIntent
}

#[cfg(test)]
mod tests {
    use intents_spec::{Address, Index, Intent};

    use crate::diagnostic::Code;
    use crate::intent::compile_intent;
    use crate::test_support::edit;
    use crate::Catalog;

    const SEND: &str = r#"{
  "spec": "intents@1",
  "kind": "interface",
  "id": "demo/lamports.send",
  "version": "1.0.0",
  "index": { "approveNewVersions": false, "approvals": { "demo/demo.lamports.send": ["1.0.0"] } },
  "inputs": [
    { "name": "vault", "type": "address", "signer": true },
    { "name": "recipient", "type": "address" },
    { "name": "level", "type": "u8", "default": "0" },
    { "name": "amount", "type": "u64" }
  ],
  "outputs": [],
  "display": "Send {inputs.amount} lamports to {inputs.recipient}",
  "keywords": ["transfer"],
  "postConditions": [
    { "outflow": { "from": "{inputs.vault}", "mint": "11111111111111111111111111111111", "max": "{inputs.amount}" } }
  ],
  "examples": [
    { "inputs": { "recipient": "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM", "amount": "1000" }, "sentence": "Send 1000 lamports to 9WzD…AWWM" }
  ]
}"#;
    const SEND_IMPLEMENTATION: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "demo/demo.lamports.send",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "demo/lamports.send@^1",
  "message": "send {inputs.amount} lamports to {inputs.recipient} at level {inputs.level} (0 is low, 1 is high)",
  "recipe": {
    "kind": "static",
    "accounts": [
      { "name": "vault", "address": "{inputs.vault}", "signer": true, "writable": true },
      { "name": "recipient", "address": "{inputs.recipient}", "writable": true }
    ],
    "instructions": [
      {
        "program": "11111111111111111111111111111111",
        "accounts": ["vault", "recipient"],
        "data": [
          { "value": "02000000", "encoding": "hex" },
          { "value": "{inputs.amount}", "encoding": "u64le" }
        ]
      }
    ]
  },
  "postConditions": [
    { "invokesOnly": ["11111111111111111111111111111111"] }
  ]
}"#;
    const VAULT: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
    const RECIPIENT: &str = "9aBcGQ7GmCAqXyJTHWqqMtDGvmx6GDDa4AmBfDNwzVuL";
    const LEVEL: u8 = 2;
    const AMOUNT: &str = r#""amount": "1000""#;

    fn catalog(interface: &str, implementation: &str) -> Catalog {
        let mut catalog = Catalog::default().with_publisher("demo", Address([8; 32]));
        catalog.compile_interface(interface).unwrap();
        catalog.compile_implementation(implementation).unwrap();

        catalog
    }

    fn send(inputs: &str) -> String {
        format!(
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "demo/lamports.send@^1",
                "implementation": "demo/demo.lamports.send@^1", "inputs": {{ {inputs}, {AMOUNT} }} }}"#
        )
    }

    fn level(inputs: &str, catalog: &Catalog) -> Vec<u8> {
        let bytes = compile_intent(&send(inputs), catalog).unwrap().bytes;

        Intent::parse(&bytes).unwrap().input(Index::new(LEVEL)).unwrap().to_vec()
    }

    #[test]
    fn an_omitted_input_takes_its_default() {
        let catalog = catalog(SEND, SEND_IMPLEMENTATION);
        let inputs = format!(r#""vault": "{VAULT}", "recipient": "{RECIPIENT}""#);

        assert_eq!(level(&inputs, &catalog), [0]);
    }

    #[test]
    fn a_stated_input_overrides_its_default() {
        let catalog = catalog(SEND, SEND_IMPLEMENTATION);
        let inputs = format!(r#""vault": "{VAULT}", "recipient": "{RECIPIENT}", "level": "1""#);

        assert_eq!(level(&inputs, &catalog), [1]);
    }

    #[test]
    fn an_omitted_input_without_a_default_is_missing() {
        let catalog = catalog(SEND, SEND_IMPLEMENTATION);
        let report = compile_intent(&send(&format!(r#""vault": "{VAULT}""#)), &catalog).unwrap_err();

        assert_eq!(report.codes(), [Code::MissingKey]);
        assert_eq!(report.diagnostics[0].message, "missing the input `recipient`");
    }

    /// The signer reads every value, so a default that the message does not print does not apply.
    #[test]
    fn a_default_that_the_message_does_not_print_is_missing() {
        let interface = edit(SEND, r#""default": "0""#, r#""default": "0", "affects": false"#);
        let implementation = edit(SEND_IMPLEMENTATION, " at level {inputs.level} (0 is low, 1 is high)", "");
        let catalog = catalog(&interface, &implementation);
        let report =
            compile_intent(&send(&format!(r#""vault": "{VAULT}", "recipient": "{RECIPIENT}""#)), &catalog).unwrap_err();

        assert_eq!(report.codes(), [Code::MissingKey]);
        assert_eq!(report.diagnostics[0].message, "missing the input `level`");
        assert!(report.diagnostics[0].help.as_deref().is_some_and(|help| help.contains("does not print")));
    }

    /// An optional input that names another input as its default takes that input's value when the
    /// intent leaves it out, and stays absent when the intent states `null`.
    #[test]
    fn an_optional_input_takes_another_inputs_value() {
        let interface = edit(
            SEND,
            r#"{ "name": "recipient", "type": "address" }"#,
            r#"{ "name": "recipient", "type": "address" },
    { "name": "backup", "type": "address", "optional": true, "default": "{inputs.recipient}" }"#,
        );
        let implementation = edit(
            SEND_IMPLEMENTATION,
            "send {inputs.amount} lamports to {inputs.recipient}",
            "send {inputs.amount} lamports to {inputs.recipient} with backup {inputs.backup}",
        );
        let catalog = catalog(&interface, &implementation);
        let backup = |inputs: &str| {
            let bytes = compile_intent(&send(inputs), &catalog).unwrap().bytes;

            Intent::parse(&bytes).unwrap().input(Index::new(2)).unwrap().to_vec()
        };
        let recipient = bs58::decode(RECIPIENT).into_vec().unwrap();

        assert_eq!(
            backup(&format!(r#""vault": "{VAULT}", "recipient": "{RECIPIENT}""#)),
            [&[1], &recipient[..]].concat()
        );
        assert_eq!(backup(&format!(r#""vault": "{VAULT}", "recipient": "{RECIPIENT}", "backup": null"#)), [0]);
    }
}
