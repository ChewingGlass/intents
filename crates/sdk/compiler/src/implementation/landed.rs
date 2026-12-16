//! An implementation's event layouts and its landed bindings (`DESIGN.md`, 4.1). `events` names
//! each event that a program of the implementation emits, with its borsh layout. `landed` gives each
//! landed output of the interface from an event of the intent's own transaction, or from the change
//! of a token balance in it.

use intents_spec::wire::Text;
use intents_spec::LandedV1;

use intents_spec::{AddressSource, BaseType, Index, LandedSource, Place, ValueRef, ValueType};

use super::accounts::Table;
use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::address;
use crate::envelope::reported;
use crate::event_layout::{discriminator, read_fields, EventLayout};
use crate::reader::{list, Node, Object};
use crate::reference::{parse_value, ValueText};
use crate::scope::Field;

/// An event's `program`, which resolves after the recipe, when the accounts are known.
pub(super) struct PendingProgram {
    text: String,
    pointer: String,
}

/// The keys of a binding that reads an event.
const EVENT_KEYS: [&str; 2] = ["event", "field"];

impl Build<'_, '_> {
    /// `{ "<Name>": { "program": "…", "fields": [ … ] } }`, with Anchor's discriminator.
    pub(super) fn read_events(&mut self, node: &Node<'_>) {
        let Some(mut object) = node.object(self.sink) else { return };
        let names: Vec<String> = node.value.as_object().map(|map| map.keys().cloned().collect()).unwrap_or_default();

        for name in names {
            let Some(event) = object.field(&name) else { continue };

            if let Some((layout, program)) = self.read_event(&name, &event) {
                self.events.push(layout);
                self.event_programs.push(program);
            }
        }

        object.finish(self.sink);
    }

    fn read_event(&mut self, name: &str, node: &Node<'_>) -> Option<(EventLayout, PendingProgram)> {
        let mut object = node.object(self.sink)?;
        let program = object.required("program", self.sink).and_then(|program| {
            let text = program.str(self.sink)?.to_owned();

            Some(PendingProgram { text, pointer: program.pointer })
        });
        let fields = object.required("fields", self.sink).and_then(|fields| read_fields(&fields, self.sink));
        object.finish(self.sink);

        let layout = EventLayout {
            name: name.to_owned(),
            program: ValueRef::default(),
            discriminator: discriminator(name),
            fields: fields?,
        };

        Some((layout, program?))
    }

    /// Each event's program: an address, an address input, or an account whose address is static.
    /// The program of an account that the recipe derives is not known until the intent lands.
    pub(super) fn resolve_event_programs(&mut self) {
        let pending = std::mem::take(&mut self.event_programs);

        for (index, program) in pending.iter().enumerate() {
            let value = serde_json::Value::from(program.text.as_str());
            let node = Node { value: &value, pointer: program.pointer.clone() };
            let resolved = self.read_value(&node, self.accounts.len(), Table::Static).and_then(|value| {
                let account =
                    if let ValueRef::Account(account) = value { self.accounts.get(usize::from(account)) } else { None };
                let account = account.and_then(|account| account.address().ok());

                match (value, account) {
                    (value, _) if Place::EventProgram.allows(value) => Some(value),
                    (ValueRef::Account(_), Some(AddressSource::Static { address, .. })) => {
                        Some(ValueRef::ImplementationAddress(address))
                    }
                    _ => {
                        self.sink.push(
                            Diagnostic::new(
                                Code::InvalidValue,
                                &program.pointer,
                                "an event's program is fixed before the intent lands",
                            )
                            .help("name a program address, an address input, or an account with a static address"),
                        );
                        None
                    }
                }
            });

            if let (Some(resolved), Some(event)) = (resolved, self.events.get_mut(index)) {
                event.program = resolved;
            }
        }
    }

    /// `{ "<landed output>": <binding> }`, read after the recipe, so that a balance can name an
    /// output.
    pub(super) fn read_landed(&mut self, node: &Node<'_>) {
        let Some(mut object) = node.object(self.sink) else { return };
        let names: Vec<String> = node.value.as_object().map(|map| map.keys().cloned().collect()).unwrap_or_default();

        for name in names {
            let Some(binding) = object.field(&name) else { continue };

            if let Some(binding) = self.read_landed_binding(&name, &binding) {
                self.landed.push(binding);
            }
        }

        object.finish(self.sink);
    }

    /// The binding of the landed output `name`, which an outcome's outputs also read.
    pub(super) fn read_landed_binding(&mut self, name: &str, node: &Node<'_>) -> Option<LandedV1> {
        let output = self.schema.landed.iter().position(|field| field.name == name);

        let Some((output, field)) =
            output.and_then(|index| Some((u8::try_from(index).ok()?, self.schema.landed.get(index)?)))
        else {
            let known: Vec<&str> = self.schema.landed.iter().map(|field| field.name.as_str()).collect();
            self.sink.push(
                Diagnostic::new(
                    Code::UnknownReference,
                    &node.pointer,
                    format!("the interface has no landed output `{name}`"),
                )
                .help(match known.is_empty() {
                    true => "the interface states no `landedOutputs`".to_owned(),
                    false => format!("its landed outputs are {}", list(&known)),
                }),
            );
            return None;
        };

        self.read_binding(node, field.clone()).map(|source| LandedV1::new(Index::new(output), source))
    }

    fn read_binding(&mut self, node: &Node<'_>, output: Field) -> Option<LandedSource> {
        let mut object = node.object(self.sink)?;
        let source = match object.field("delta") {
            Some(delta) => self.read_delta(&delta, &output),
            None => self.read_event_binding(&mut object, &output),
        };
        object.finish(self.sink);

        source
    }

    /// `{ "event": "<Name>", "field": "<field>" | ["<field>", …] }`. The fields add up over every
    /// event that matches, such as the two parts of a withdrawal that a vault pays from its
    /// available tokens and from a reserve.
    fn read_event_binding(&mut self, object: &mut Object<'_>, output: &Field) -> Option<LandedSource> {
        let pointer = object.pointer().to_owned();
        let event = object.required("event", self.sink).and_then(|event| self.read_event_name(&event));
        let field = object.field("field");
        let event = event?;

        let Some(field) = field else {
            self.sink.push(
                Diagnostic::new(Code::MissingKey, &pointer, "an event binding names a `field`")
                    .help(format!("the keys are {}", list(&EVENT_KEYS))),
            );
            return None;
        };

        Some(LandedSource::Sum { event: Index::new(event), path: self.read_paths(&field, event, output)? })
    }

    pub(super) fn read_event_name(&mut self, node: &Node<'_>) -> Option<u8> {
        let name = node.str(self.sink)?;
        let position = self.events.iter().position(|event| event.name == name);

        match position.and_then(|position| u8::try_from(position).ok()) {
            Some(index) => Some(index),
            None => {
                let known: Vec<&str> = self.events.iter().map(|event| event.name.as_str()).collect();
                self.sink.push(
                    Diagnostic::new(Code::UnknownReference, &node.pointer, format!("no event is named `{name}`")).help(
                        match known.is_empty() {
                            true => "declare the event in the implementation's `events`".to_owned(),
                            false => format!("the events are {}", list(&known)),
                        },
                    ),
                );
                None
            }
        }
    }

    /// One field, or several, joined by `+` in the pool. The fields add up, so each is an unsigned
    /// integer, and so is the output.
    fn read_paths(&mut self, node: &Node<'_>, event: u8, output: &Field) -> Option<Text> {
        let paths: Vec<(String, String)> = match node.value.as_array() {
            Some(_) => node
                .array(self.sink)?
                .iter()
                .map(|path| Some((path.str(self.sink)?.to_owned(), path.pointer.clone())))
                .collect::<Option<_>>()?,
            None => vec![(node.str(self.sink)?.to_owned(), node.pointer.clone())],
        };
        let fits: Vec<Option<()>> =
            paths.iter().map(|(path, pointer)| self.check_path(event, path, pointer, output)).collect();

        if paths.is_empty() {
            self.sink.push(Diagnostic::new(Code::InvalidValue, &node.pointer, "name at least one field"));
        }

        fits.into_iter().collect::<Option<Vec<()>>>()?;
        let joined: Vec<&str> = paths.iter().map(|(path, _)| path.as_str()).collect();

        Some(self.pool.add(joined.join("+").as_bytes()))
    }

    fn check_path(&mut self, event: u8, path: &str, pointer: &str, output: &Field) -> Option<()> {
        let layout = self.events.get(usize::from(event))?;
        let base = match layout.field_type(path) {
            Ok(base) => base,
            Err(reason) => {
                self.sink.push(Diagnostic::new(Code::UnknownReference, pointer, reason));
                return None;
            }
        };
        let wanted = output.shape.value_type;

        if !(base.is_unsigned() && wanted.base.is_unsigned() && !wanted.array) {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                pointer,
                format!(
                    "`{path}` is a `{}`, which does not fit the landed output `{}`, a `{}`. Only unsigned integers add up",
                    crate::value_type::name(base),
                    output.name,
                    crate::value_type::name(wanted.base),
                ),
            ));
            return None;
        }

        Some(())
    }

    /// `{ "owner": …, "mint": …, "direction"?: "increase" | "decrease" }`: how much the owner's
    /// balance of the mint grew or shrank in the transaction.
    fn read_delta(&mut self, node: &Node<'_>, output: &Field) -> Option<LandedSource> {
        let mut object = node.object(self.sink)?;
        let owner = object.required("owner", self.sink).and_then(|owner| self.read_balance_value(&owner, false));
        let mint = object.required("mint", self.sink).and_then(|mint| self.read_balance_value(&mint, true));
        let decrease = object.field("direction").and_then(|direction| match direction.str(self.sink)? {
            "increase" => Some(false),
            "decrease" => Some(true),
            other => {
                self.sink.push(
                    Diagnostic::new(Code::InvalidValue, &direction.pointer, format!("`{other}` is not a direction"))
                        .help("the directions are `increase` and `decrease`"),
                );
                None
            }
        });
        let pointer = object.pointer().to_owned();
        object.finish(self.sink);

        self.check_integer_output(output, &pointer)?;
        let (owner, mint) = (owner?, mint?);

        Some(match decrease.unwrap_or(false) {
            true => LandedSource::decrease(owner, mint),
            false => LandedSource::increase(owner, mint),
        })
    }

    /// An input, an output, or an address. A balance is read after the intent lands, when only these
    /// are known without the recipe's accounts.
    fn read_balance_value(&mut self, node: &Node<'_>, mint: bool) -> Option<ValueRef> {
        let text = node.str(self.sink)?;
        let reference = matches!(reported(parse_value(text), node, self.sink)?, ValueText::Reference(_));

        if !reference {
            let bytes = reported(address(text), node, self.sink)?;

            return Some(ValueRef::ImplementationAddress(Index::new(self.addresses.index(bytes.into()))));
        }

        let value = self.read_value(node, 0, Table::Static)?;
        let base = match value {
            ValueRef::Input(input) => self.schema.inputs.get(usize::from(input)).map(|field| field.shape.value_type),
            ValueRef::Output(output) => {
                self.schema.outputs.get(usize::from(output)).map(|field| field.shape.value_type)
            }
            ValueRef::None(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Address(_)
            | ValueRef::ImplementationAddress(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::IntentInterface(_)
            | ValueRef::IntentImplementation(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::StatedBuild(_) => None,
        };

        match base {
            Some(ValueType { base: BaseType::Mint, array: false }) => Some(value),
            Some(ValueType { base: BaseType::Address, array: false }) if !mint => Some(value),
            _ => {
                let wanted = if mint { "a mint input or output" } else { "an address input or output" };
                self.sink.push(Diagnostic::new(
                    Code::InvalidValue,
                    &node.pointer,
                    format!("a balance names {wanted}, or an address"),
                ));
                None
            }
        }
    }

    fn check_integer_output(&mut self, output: &Field, pointer: &str) -> Option<()> {
        let wanted = output.shape.value_type;

        if wanted.array || !wanted.base.is_unsigned() {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                pointer,
                format!(
                    "the landed output `{}` is not an unsigned integer, so it cannot hold a balance change",
                    output.name
                ),
            ));
            return None;
        }

        Some(())
    }
}

#[cfg(test)]
mod tests {
    use intents_spec::{Implementation, Interface, LandedSource};

    use crate::diagnostic::Code;
    use crate::test_support::{edit, publishers};
    use crate::Catalog;

    const DEPOSIT: &str = include_str!("../../../../../definitions/chewing.glass/interfaces/vault/deposit.json");
    const KAMINO_DEPOSIT: &str =
        include_str!("../../../../../definitions/chewing.glass/implementations/kamino/vault/deposit.json");
    const REDEEM: &str = include_str!("../../../../../definitions/chewing.glass/interfaces/vault/redeem.json");
    const REDEMPTION: &str = include_str!("../../../../../definitions/chewing.glass/interfaces/vault/redemption.json");
    const HASTRA_REDEMPTION: &str =
        include_str!("../../../../../definitions/chewing.glass/implementations/hastra/wylds/vault/redemption.json");
    const REQUEST: &str =
        include_str!("../../../../../definitions/chewing.glass/interfaces/vault/requestWithdrawal.json");
    const CANCEL: &str = include_str!("../../../../../definitions/chewing.glass/interfaces/vault/cancelRequest.json");
    const HASTRA_REQUEST: &str = include_str!(
        "../../../../../definitions/chewing.glass/implementations/hastra/wylds/vault/requestWithdrawal.json"
    );
    const HASTRA_CANCEL: &str =
        include_str!("../../../../../definitions/chewing.glass/implementations/hastra/wylds/vault/cancelRequest.json");
    const HASTRA_REDEEM: &str =
        include_str!("../../../../../definitions/chewing.glass/implementations/hastra/wylds/vault/redeem.json");

    fn deposits() -> Catalog {
        let mut catalog = crate::test_support::with_reads(publishers());
        catalog.compile_interface(DEPOSIT).unwrap();

        catalog
    }

    fn redeems() -> Catalog {
        let mut catalog = publishers();
        for text in [REDEMPTION, REDEEM, REQUEST, CANCEL] {
            catalog.compile_interface(text).unwrap();
        }

        for text in [HASTRA_REDEMPTION, HASTRA_REQUEST, HASTRA_CANCEL] {
            catalog.compile_implementation(text).unwrap();
        }

        catalog
    }

    fn codes(catalog: &mut Catalog, text: &str) -> Vec<Code> {
        catalog.compile_implementation(text).err().map(|report| report.codes()).unwrap_or_default()
    }

    #[test]
    fn binds_each_landed_output_to_its_event() {
        let mut catalog = deposits();
        let interface_bytes = catalog.compile_interface(DEPOSIT).unwrap().bytes.clone();
        let bytes = catalog.compile_implementation(KAMINO_DEPOSIT).unwrap().bytes.clone();
        let implementation = Implementation::parse(&bytes).unwrap();
        let interface = Interface::parse(&interface_bytes).unwrap();
        let [shares, assets] = implementation.landed().unwrap() else { panic!("two bindings") };

        assert_eq!(interface.landed_outputs().unwrap().len(), 2);
        assert!(matches!(shares.source(), Ok(LandedSource::Sum { event, .. }) if event == intents_spec::Index::new(0)));
        let Ok(LandedSource::Sum { path, .. }) = assets.source() else { panic!("a sum binding") };
        assert_eq!(implementation.text(path).unwrap(), b"tokenToDeposit+crankFundsToDeposit");
    }

    /// A landed output is known only after the transaction lands, and nothing checks it, so a
    /// postcondition cannot bound it and a plan's message cannot show it.
    #[test]
    fn refuses_a_landed_output_where_the_plan_needs_it() {
        let mut catalog = deposits();
        let in_post_condition = edit(
            KAMINO_DEPOSIT,
            r#""postConditions": ["#,
            r#""postConditions": [
    { "inflow": { "to": "{inputs.owner}", "mint": "{outputs.shareMint}", "min": "{landed.sharesMinted}" } },"#,
        );
        let as_output = edit(&in_post_condition, "{landed.sharesMinted}", "{outputs.sharesMinted}");
        let in_message = edit(KAMINO_DEPOSIT, "for at least {inputs.minShares}", "for {landed.sharesMinted}");

        assert_eq!(codes(&mut catalog, &in_post_condition), [Code::ReferenceNotAllowed]);
        assert_eq!(codes(&mut catalog, &as_output), [Code::ReferenceNotAllowed]);
        assert_eq!(codes(&mut catalog, &in_message), [Code::ReferenceNotAllowed]);
    }

    #[test]
    fn refuses_a_binding_that_does_not_fit_its_output() {
        let mut catalog = deposits();
        let signed = edit(KAMINO_DEPOSIT, r#"["sharesToMint", "u64"]"#, r#"["sharesToMint", "i64"]"#);
        let unknown = edit(KAMINO_DEPOSIT, r#""field": "sharesToMint""#, r#""field": "sharesMinted""#);
        let no_event = edit(
            KAMINO_DEPOSIT,
            r#""sharesMinted": { "event": "DepositResultEvent""#,
            r#""sharesMinted": { "event": "Deposit""#,
        );
        let no_output = edit(KAMINO_DEPOSIT, r#""sharesMinted": {"#, r#""shares": {"#);

        assert_eq!(codes(&mut catalog, &signed), [Code::InvalidValue]);
        assert_eq!(codes(&mut catalog, &unknown), [Code::UnknownReference]);
        assert_eq!(codes(&mut catalog, &no_event), [Code::UnknownReference]);
        assert_eq!(codes(&mut catalog, &no_output), [Code::UnknownReference]);
    }

    #[test]
    fn compiles_a_flow_with_event_outcomes() {
        let mut catalog = redeems();
        let bytes = catalog.compile_implementation(HASTRA_REDEEM).unwrap().bytes.clone();
        let implementation = Implementation::parse(&bytes).unwrap();
        let [fulfilled, cancelled] = implementation.outcomes().unwrap() else { panic!("two outcomes") };

        assert_eq!(implementation.text(fulfilled.name).unwrap(), b"fulfilled");
        assert_eq!(implementation.outcome_outputs(fulfilled).unwrap().len(), 1);
        assert_eq!(implementation.outcome_outputs(cancelled).unwrap().len(), 0);
        assert_eq!(implementation.text(fulfilled.message).unwrap(), b"Hastra paid {l0} of {i2} to {i0}");
    }

    #[test]
    fn an_outcome_filters_an_address_and_reads_only_its_events_fields() {
        let mut catalog = redeems();
        let no_address = edit(
            HASTRA_REDEEM,
            r#""where": { "user": "{inputs.owner}", "vault": "{inputs.asset}" } },
        "message": "Hastra"#,
            r#""where": { "amount": "{inputs.amount}" } },
        "message": "Hastra"#,
        );
        let other_field = edit(HASTRA_REDEEM, "{event.amount} of wYLDS", "{event.admin.key} of wYLDS");
        let outputs = r#""outputs": { "assetsPaid": { "event": "RedeemCompleted", "field": "amount" } }"#;
        let unbound = edit(HASTRA_REDEEM, outputs, r#""outputs": {}"#);
        let other_event =
            edit(HASTRA_REDEEM, r#""event": "RedeemCompleted", "field""#, r#""event": "RedemptionCancelled", "field""#);

        assert_eq!(codes(&mut catalog, &no_address), [Code::MissingKey]);
        assert_eq!(codes(&mut catalog, &other_field), [Code::UnknownReference]);
        assert_eq!(codes(&mut catalog, &unbound), [Code::ReferenceNotAllowed]);
        assert_eq!(codes(&mut catalog, &other_event), [Code::InvalidValue]);
    }
}
