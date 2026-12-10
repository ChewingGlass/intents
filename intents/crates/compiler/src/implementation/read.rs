//! A static read (`DESIGN.md`, 4.20): each output of a read interface is a computed expression.

use sdp_intents_spec::RecipeKind;

use super::accounts::Table;
use super::recipe::Recipe;
use super::Build;
use crate::diagnostic::{Code, Diagnostic};
use crate::reader::Object;

impl Build<'_, '_> {
    /// `{ "accounts": [ … ], "outputs": { "amount": { "u64": { "account": "{accounts.tokenAccount}",
    /// "owner": "…", "offset": "64" } } } }`.
    pub(super) fn read_static_read(&mut self, object: &mut Object<'_>) -> Option<Recipe> {
        if let Some(accounts) = object.required("accounts", self.sink) {
            self.read_accounts(&accounts, Table::Static);
        }

        let mut outputs = object.required("outputs", self.sink)?.object(self.sink)?;
        let schema = self.schema;
        let nodes: Vec<Option<_>> =
            schema.outputs.iter().map(|output| outputs.required(&output.name, self.sink)).collect();
        outputs.finish(self.sink);
        let nodes = nodes.into_iter().collect::<Option<Vec<_>>>()?;

        let computed: Vec<Option<u8>> = nodes.iter().map(|node| self.read_expression(node)).collect();
        self.computed_outputs = computed.into_iter().collect::<Option<Vec<_>>>()?;
        self.check_computed_types();

        Some(Recipe { kind: RecipeKind::Read, url: Vec::new(), shielded: None })
    }

    /// A computed output is an unsigned integer or a key, which a node's value fits.
    fn check_computed_types(&mut self) {
        let unfit = self.schema.outputs.iter().find(|output| {
            let value_type = output.shape.value_type;
            let scalar = value_type.base.is_unsigned()
                || matches!(value_type.base, sdp_intents_spec::BaseType::Address | sdp_intents_spec::BaseType::Mint);

            value_type.array || !scalar
        });

        if let Some(output) = unfit {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                "/recipe/outputs",
                format!("the computed output `{}` is not an unsigned integer, an address, or a mint", output.name),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_spec::{ComputeNode, Implementation, Interface, RecipeKind, ValueRef, ValueSource};

    use crate::diagnostic::Code;
    use crate::test_support::{edit, publishers, TOKEN_TRANSFER};

    const TOKEN_BALANCE: &str = include_str!("../../../../definitions/chewing.glass/interfaces/token/balance.json");
    const SPL_TOKEN_BALANCE: &str =
        include_str!("../../../../definitions/chewing.glass/implementations/splToken/balance.json");

    #[test]
    fn compiles_a_balance_that_selects_zero_for_a_missing_account() {
        let mut catalog = publishers();
        let interface = catalog.compile_interface(TOKEN_BALANCE).unwrap().bytes.clone();
        let compiled = catalog.compile_implementation(SPL_TOKEN_BALANCE).unwrap();
        let implementation = Implementation::parse(&compiled.bytes).unwrap();
        let nodes: Vec<ComputeNode> =
            implementation.compute_nodes().unwrap().iter().map(|node| node.node().unwrap()).collect();
        let interface = Interface::parse(&interface).unwrap();

        assert!(interface.is_read());
        assert_eq!(interface.output_amount_mint(0), Ok(ValueRef { source: ValueSource::Input, index: 1 }));
        assert_eq!(implementation.recipe(), Ok(RecipeKind::Read));
        assert_eq!(implementation.computed_outputs().unwrap(), [3]);
        assert!(matches!(
            nodes.as_slice(),
            [
                ComputeNode::Exists(0),
                ComputeNode::Field { account: 0, offset: 64, .. },
                ComputeNode::Value(ValueRef { source: ValueSource::Literal, .. }),
                ComputeNode::Select { condition: 0, then: 1, otherwise: 2 }
            ]
        ));
    }

    #[test]
    fn a_read_interface_refuses_a_postcondition_and_a_signer() {
        let text = edit(TOKEN_BALANCE, r#""type": "address" }"#, r#""type": "address", "signer": true }"#);
        let text = edit(
            &text,
            r#""postConditions": []"#,
            r#""postConditions": [{ "noOtherOutflows": { "from": "{inputs.owner}" } }]"#,
        );
        let report = publishers().compile_interface(&text).map(|_| ()).unwrap_err();

        assert_eq!(report.codes(), [Code::InvalidValue, Code::InvalidValue]);
    }

    #[test]
    fn only_a_read_interface_takes_a_read_recipe() {
        let mut catalog = publishers();
        catalog.compile_interface(TOKEN_TRANSFER).unwrap();
        let text = edit(SPL_TOKEN_BALANCE, "chewing.glass/token.balance@^1", "chewing.glass/token.transfer@^1");
        let report = catalog.compile_implementation(&text).map(|_| ()).unwrap_err();

        assert!(report.codes().contains(&Code::InvalidValue));
    }
}

#[cfg(test)]
mod computed_tests {
    use sdp_intents_spec::{BinaryOp, ComputeNode, Implementation, ValueRef, ValueSource};

    use crate::diagnostic::Code;
    use crate::test_support::{edit, publishers};

    const QUOTE: &str = include_str!("../../../../definitions/chewing.glass/interfaces/multisig/propose/quote.json");
    const SQUADS_QUOTE: &str =
        include_str!("../../../../definitions/chewing.glass/implementations/squads/v4/propose/quote.json");

    #[test]
    fn compiles_a_computed_output_as_nodes_in_post_order() {
        let mut catalog = publishers();
        catalog.compile_interface(QUOTE).unwrap();
        let compiled = catalog.compile_implementation(SQUADS_QUOTE).unwrap();
        let implementation = Implementation::parse(&compiled.bytes).unwrap();
        let nodes: Vec<ComputeNode> =
            implementation.compute_nodes().unwrap().iter().map(|node| node.node().unwrap()).collect();

        assert_eq!(implementation.computed_outputs().unwrap(), [2]);
        assert!(matches!(
            nodes.as_slice(),
            [
                ComputeNode::Field { offset: 78, .. },
                ComputeNode::Value(_),
                ComputeNode::Binary { op: BinaryOp::Add, left: 0, right: 1 }
            ]
        ));
    }

    #[test]
    fn refuses_an_unknown_operation_and_a_wrong_operand_count() {
        let mut catalog = publishers();
        catalog.compile_interface(QUOTE).unwrap();

        for (from, to) in [(r#""add": ["#, r#""plus": ["#), (r#""add": ["#, r#""mulDiv": ["#)] {
            let text = edit(SQUADS_QUOTE, from, to);
            let report = catalog.compile_implementation(&text).map(|_| ()).unwrap_err();

            assert!(report.codes().contains(&Code::InvalidValue), "{to}");
        }
    }

    /// The Squads quote with an output that compares the multisig with `literal`.
    fn compared_with(literal: &str) -> String {
        let mut json: serde_json::Value = serde_json::from_str(SQUADS_QUOTE).unwrap();
        let output = json.pointer_mut("/recipe/outputs/transactionIndex").unwrap();
        *output = serde_json::json!({ "equals": ["{inputs.multisig}", literal] });

        json.to_string()
    }

    fn compared_literal(literal: &str) -> Result<ValueRef, crate::diagnostic::Report> {
        let mut catalog = publishers();
        catalog.compile_interface(QUOTE).unwrap();
        let compiled = catalog.compile_implementation(&compared_with(literal))?;
        let implementation = Implementation::parse(&compiled.bytes).unwrap();
        let nodes = implementation.compute_nodes().unwrap();
        let ComputeNode::Binary { right, .. } = nodes.last().unwrap().node().unwrap() else { panic!("an equals") };
        let ComputeNode::Value(value) = nodes[usize::from(right)].node().unwrap() else { panic!("a value") };

        Ok(value)
    }

    #[test]
    fn an_all_digit_address_in_an_expression_is_an_address() {
        let system_program = compared_literal("11111111111111111111111111111111").unwrap();
        let wrapped_sol = compared_literal("So11111111111111111111111111111111111111112").unwrap();

        assert_eq!(system_program.source, ValueSource::Address);
        assert_eq!(wrapped_sol.source, ValueSource::Address);
    }

    #[test]
    fn an_integer_of_at_most_31_digits_is_an_integer() {
        let value = compared_literal("9999999999999999999999999999999").unwrap();

        assert_eq!(value.source, ValueSource::Literal);
    }

    #[test]
    fn refuses_a_literal_of_an_address_length_that_is_not_an_address() {
        for literal in ["22222222222222222222222222222222", "100000000000000000000000000000000"] {
            let report = compared_literal(literal).unwrap_err();

            assert_eq!(report.codes(), [Code::InvalidValue], "{literal}");
            assert!(report.diagnostics[0].message.contains("is an address"), "{literal}");
        }
    }

    /// The Squads quote with its output guarded by an `ensure` over an `and` and an `or`.
    fn ensured() -> String {
        let mut json: serde_json::Value = serde_json::from_str(SQUADS_QUOTE).unwrap();
        let output = json.pointer_mut("/recipe/outputs/transactionIndex").unwrap();
        let condition = serde_json::json!({
            "and": [{ "or": ["0", "1"] }, { "equals": ["{inputs.multisig}", "{accounts.multisig}"] }]
        });
        *output = serde_json::json!({ "ensure": [condition, output.take()] });

        json.to_string()
    }

    #[test]
    fn an_output_can_ensure_a_condition() {
        let mut catalog = publishers();
        catalog.compile_interface(QUOTE).unwrap();

        let compiled = catalog.compile_implementation(&ensured()).unwrap();
        let implementation = Implementation::parse(&compiled.bytes).unwrap();
        let output = *implementation.computed_outputs().unwrap().first().unwrap();
        let nodes = implementation.compute_nodes().unwrap();

        assert!(matches!(nodes[usize::from(output)].node().unwrap(), ComputeNode::Ensure { .. }));
    }
}
