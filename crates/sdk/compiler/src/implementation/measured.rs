//! An implementation's measurements (`DESIGN.md`, 4.1). `measured` gives each measured output of the
//! interface from the change of a token balance in the intent's own transaction, or from a field
//! of an account of the recipe after the step.

use intents_spec::{BaseType, Index, Measurement, MeasurementV1, RecipeKind, ValueRef, ValueType};

use super::accounts::{read_integer, Table};
use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::address;
use crate::envelope::reported;
use crate::reader::{list, Node};
use crate::reference::{parse_value, ValueText};
use crate::scope::Field;

impl Build<'_, '_> {
    /// `{ "<measured output>": <measurement> }`, read after the recipe, so that a balance can name an
    /// output and a field can name an account. `recipe` is `None` when the recipe does not compile.
    pub(super) fn read_measured(&mut self, node: &Node<'_>, recipe: Option<RecipeKind>) {
        let Some(entries) = node.entries(self.sink) else { return };

        for (name, measurement) in entries {
            if let Some(measurement) = self.read_measurement(name, &measurement, recipe) {
                self.measurements.push(measurement);
            }
        }
    }

    /// The measurement of the measured output `name`.
    pub(super) fn read_measurement(
        &mut self,
        name: &str,
        node: &Node<'_>,
        recipe: Option<RecipeKind>,
    ) -> Option<MeasurementV1> {
        let output = self.schema.measured_outputs.iter().position(|field| field.name == name);

        let Some((output, field)) =
            output.and_then(|index| Some((u8::try_from(index).ok()?, self.schema.measured_outputs.get(index)?)))
        else {
            let known: Vec<&str> = self.schema.measured_outputs.iter().map(|field| field.name.as_str()).collect();
            self.sink.push(
                Diagnostic::new(
                    Code::UnknownReference,
                    &node.pointer,
                    format!("the interface has no measured output `{name}`"),
                )
                .help(match known.is_empty() {
                    true => "the interface states no `measuredOutputs`".to_owned(),
                    false => format!("its measured outputs are {}", list(&known)),
                }),
            );
            return None;
        };

        let source = self.read_measurement_source(node, field.clone(), recipe);

        source.map(|source| MeasurementV1::new(Index::new(output), source))
    }

    fn read_measurement_source(
        &mut self,
        node: &Node<'_>,
        output: Field,
        recipe: Option<RecipeKind>,
    ) -> Option<Measurement> {
        let mut object = node.object(self.sink)?;
        let source = match object.field("field") {
            Some(field) => self.read_field(&field, &output, recipe),
            None => object.required("delta", self.sink).and_then(|delta| self.read_delta(&delta, &output)),
        };
        object.finish(self.sink);

        source
    }

    /// `{ "account": "{accounts.obligation}", "owner": "<program>", "offset": "1208" }`: the unsigned
    /// integer at the offset of the account after the step.
    fn read_field(&mut self, node: &Node<'_>, output: &Field, recipe: Option<RecipeKind>) -> Option<Measurement> {
        let mut object = node.object(self.sink)?;
        let visible = self.accounts.len();
        let account =
            object.required("account", self.sink).and_then(|account| self.read_account_index(&account, visible));
        let owner = object.required("owner", self.sink).and_then(|owner| self.read_literal_address(&owner));
        let offset = object.required("offset", self.sink).and_then(|offset| read_integer(&offset, self.sink));
        let pointer = object.pointer().to_owned();
        object.finish(self.sink);

        self.check_integer_output(output, &pointer, "an account field")?;
        self.check_rebuilt(recipe, &pointer)?;

        Some(Measurement::field(account?, owner?, offset?))
    }

    /// A field holds what the instructions write, so the registry must build them itself.
    fn check_rebuilt(&mut self, recipe: Option<RecipeKind>, pointer: &str) -> Option<()> {
        match recipe {
            Some(RecipeKind::Static | RecipeKind::Program) | None => Some(()),
            Some(
                RecipeKind::Remote
                | RecipeKind::RemoteTransaction
                | RecipeKind::Shielded
                | RecipeKind::Read
                | RecipeKind::RemoteOutputs,
            ) => {
                let diagnostic =
                    Diagnostic::new(Code::InvalidValue, pointer, "only a static or a program recipe measures a field");
                self.sink.push(
                    diagnostic.help("the registry builds those instructions again, so no endpoint writes the field"),
                );

                None
            }
        }
    }

    /// `{ "owner": …, "mint": …, "direction"?: "increase" | "decrease" }`: how much the owner's
    /// balance of the mint grew or shrank in the transaction.
    fn read_delta(&mut self, node: &Node<'_>, output: &Field) -> Option<Measurement> {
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

        self.check_integer_output(output, &pointer, "a balance change")?;
        let (owner, mint) = (owner?, mint?);

        Some(match decrease.unwrap_or(false) {
            true => Measurement::decrease(owner, mint),
            false => Measurement::increase(owner, mint),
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
            | ValueRef::ImplementationInput(_)
            | ValueRef::NestedCall(_) => None,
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

    /// `holds` names what the measurement gives, such as `a balance change`.
    fn check_integer_output(&mut self, output: &Field, pointer: &str, holds: &str) -> Option<()> {
        let wanted = output.shape.value_type;

        if wanted.array || !wanted.base.is_unsigned() {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                pointer,
                format!("the measured output `{}` is not an unsigned integer, so it cannot hold {holds}", output.name),
            ));
            return None;
        }

        Some(())
    }
}

#[cfg(test)]
mod tests {
    use intents_spec::{Implementation, Index, Measurement, ValueRef};

    use crate::diagnostic::Code;
    use crate::test_support::{edit, publishers};
    use crate::Catalog;

    const DEPOSIT: &str = include_str!("../../../../../definitions/chewing.glass/interfaces/vault/deposit.json");
    const KAMINO_DEPOSIT: &str =
        include_str!("../../../../../definitions/chewing.glass/implementations/kamino/vault/deposit.json");
    const ONDO_DEPOSIT: &str =
        include_str!("../../../../../definitions/chewing.glass/implementations/ondo/usdy/vault/deposit.json");
    const KAMINO_LEND: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
    const SHARES_DELTA: &str = r#""sharesMinted": {
      "delta": {
        "owner": "{inputs.owner}",
        "mint": "{outputs.shareMint}"
      }
    },"#;

    fn deposits() -> Catalog {
        let mut catalog = crate::test_support::with_reads(publishers());
        catalog.compile_interface(DEPOSIT).unwrap();

        catalog
    }

    fn codes(catalog: &mut Catalog, text: &str) -> Vec<Code> {
        catalog.compile_implementation(text).err().map(|report| report.codes()).unwrap_or_default()
    }

    #[test]
    fn binds_each_measured_output_to_a_balance_change() {
        let mut catalog = deposits();
        let bytes = catalog.compile_implementation(KAMINO_DEPOSIT).unwrap().bytes.clone();
        let implementation = Implementation::parse(&bytes).unwrap();
        let sources = implementation
            .implementation_measured_outputs()
            .unwrap()
            .iter()
            .map(|measurement| (measurement.output, measurement.source().unwrap()));
        let owner = ValueRef::Input(Index::new(0));

        assert_eq!(
            sources.collect::<Vec<_>>(),
            [
                (Index::new(0), Measurement::increase(owner, ValueRef::Output(Index::new(0)))),
                (Index::new(1), Measurement::decrease(owner, ValueRef::Input(Index::new(2)))),
            ]
        );
    }

    /// A measured output is known only after the transaction lands, so a postcondition cannot bound it
    /// and a plan's message cannot show it.
    #[test]
    fn refuses_a_measured_output_where_the_plan_needs_it() {
        let mut catalog = deposits();
        let in_post_condition = edit(
            KAMINO_DEPOSIT,
            r#""postConditions": ["#,
            r#""postConditions": [
    { "inflow": { "to": "{inputs.owner}", "mint": "{outputs.shareMint}", "min": "{measured.sharesMinted}" } },"#,
        );
        let as_output = edit(&in_post_condition, "{measured.sharesMinted}", "{outputs.sharesMinted}");
        let in_message = edit(KAMINO_DEPOSIT, "for at least {inputs.minShares}", "for {measured.sharesMinted}");

        assert_eq!(codes(&mut catalog, &in_post_condition), [Code::ReferenceNotAllowed]);
        assert_eq!(codes(&mut catalog, &as_output), [Code::ReferenceNotAllowed]);
        assert_eq!(codes(&mut catalog, &in_message), [Code::ReferenceNotAllowed]);
    }

    /// `implementation` with `sharesMinted` measured as the field `field` holds.
    fn with_field(implementation: &str, field: &str) -> String {
        edit(implementation, SHARES_DELTA, &format!(r#""sharesMinted": {{ "field": {field} }},"#))
    }

    fn vault_field(offset: &str) -> String {
        format!(r#"{{ "account": "{{accounts.vault}}", "owner": "{KAMINO_LEND}", "offset": "{offset}" }}"#)
    }

    #[test]
    fn binds_a_measured_output_to_an_account_field() {
        let mut catalog = deposits();
        let text = with_field(KAMINO_DEPOSIT, &vault_field("1208"));
        let bytes = catalog.compile_implementation(&text).unwrap().bytes.clone();
        let implementation = Implementation::parse(&bytes).unwrap();
        let measurement = implementation.implementation_measured_outputs().unwrap()[0];
        let Measurement::Field { account, owner, offset, .. } = measurement.source().unwrap() else { panic!() };
        let owner = implementation.implementation_addresses().unwrap()[usize::from(owner)];

        assert_eq!((measurement.output, account, offset.get()), (Index::new(0), Index::new(0), 1208));
        assert_eq!(owner.0, crate::encoding::address(KAMINO_LEND).unwrap());
    }

    #[test]
    fn a_field_decompiles_to_the_same_bytes() {
        let mut catalog = deposits();
        let interface = catalog.compile_interface(DEPOSIT).unwrap().bytes.clone();
        let bytes =
            catalog.compile_implementation(&with_field(KAMINO_DEPOSIT, &vault_field("8"))).unwrap().bytes.clone();
        let organizations = crate::Organizations::from([(crate::test_support::SOLANA_ORG, "chewing.glass".to_owned())]);
        let json = crate::decompile_implementation(&bytes, &interface, &organizations).unwrap();

        assert_eq!(json["measured"]["sharesMinted"]["field"]["offset"], "8");
        assert_eq!(deposits().compile_implementation(&json.to_string()).unwrap().bytes, bytes);
    }

    #[test]
    fn refuses_a_field_that_does_not_fit() {
        let mut catalog = deposits();
        let not_an_account = vault_field("8").replace("{accounts.vault}", "{inputs.owner}");
        let no_offset = format!(r#"{{ "account": "{{accounts.vault}}", "owner": "{KAMINO_LEND}" }}"#);

        assert_eq!(codes(&mut catalog, &with_field(KAMINO_DEPOSIT, &vault_field("65536"))), [Code::InvalidValue]);
        assert_eq!(codes(&mut catalog, &with_field(KAMINO_DEPOSIT, &not_an_account)), [Code::InvalidValue]);
        assert_eq!(codes(&mut catalog, &with_field(KAMINO_DEPOSIT, &no_offset)), [Code::MissingKey]);
    }

    /// An endpoint builds a remote step, so it would choose what the field holds.
    #[test]
    fn refuses_a_field_of_a_remote_recipe() {
        let mut catalog = deposits();
        let field = r#"{ "account": "{accounts.usdy}", "owner": "11111111111111111111111111111111", "offset": "0" }"#;
        let report = catalog.compile_implementation(&with_field(ONDO_DEPOSIT, field)).unwrap_err();
        let [diagnostic] = report.diagnostics.try_into().unwrap();

        assert_eq!(diagnostic.message, "only a static or a program recipe measures a field");
    }

    #[test]
    fn refuses_a_binding_that_names_no_balance_or_no_output() {
        let mut catalog = deposits();
        let no_source = edit(KAMINO_DEPOSIT, r#""sharesMinted": {"#, r#""sharesMinted": {}, "assetsDeposited": {"#);
        let no_output = edit(KAMINO_DEPOSIT, r#""sharesMinted": {"#, r#""shares": {"#);

        assert_eq!(codes(&mut catalog, &no_source), [Code::MissingKey]);
        assert_eq!(codes(&mut catalog, &no_output), [Code::UnknownReference]);
    }
}
