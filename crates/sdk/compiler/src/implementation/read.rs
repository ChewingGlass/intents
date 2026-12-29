//! A static read (`DESIGN.md`, 4.20): each output of a read interface is a computed expression.

use intents_spec::wire::ComputeNodes;
use intents_spec::{Index, RecipeKind};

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

        let computed: Vec<Option<Index<ComputeNodes>>> = nodes.iter().map(|node| self.read_expression(node)).collect();
        self.computed_outputs = computed.into_iter().collect::<Option<Vec<_>>>()?;
        self.check_computed_types();

        Some(Recipe { kind: RecipeKind::Read, url: Vec::new(), shielded: None })
    }

    /// A computed output is an unsigned integer or a key, which a node's value fits.
    fn check_computed_types(&mut self) {
        let unfit = self.schema.outputs.iter().find(|output| !output.shape.value_type.is_unsigned_or_key());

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
    use intents_spec::{ComputeNode, Implementation, Index, Interface, RecipeKind, ValueRef};

    use crate::diagnostic::Code;
    use crate::test_support::{edit, publishers, TOKEN_TRANSFER};

    const TOKEN_BALANCE: &str =
        include_str!("../../../../../definitions/solana.org/compiled/interfaces/token/balance.json");
    const SPL_TOKEN_BALANCE: &str =
        include_str!("../../../../../definitions/solana.org/compiled/implementations/splToken/balance.json");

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
        assert_eq!(interface.output_amount_mint(intents_spec::Index::new(0)), Ok(ValueRef::Input(Index::new(1))));
        assert_eq!(implementation.recipe(), Ok(RecipeKind::Read));
        assert_eq!(implementation.computed_outputs().unwrap(), [Index::new(3)]);
        assert_eq!(nodes[0], ComputeNode::exists(Index::new(0)));
        assert!(
            matches!(nodes[1], ComputeNode::Field { account, offset, .. } if account == Index::new(0) && offset.get() == 64)
        );
        assert!(matches!(nodes[2], ComputeNode::Value { value: ValueRef::ImplementationLiteral(_), .. }));
        assert_eq!(nodes[3], ComputeNode::select(Index::new(0), Index::new(1), Index::new(2)));
        assert_eq!(nodes.len(), 4);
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
        let text = edit(SPL_TOKEN_BALANCE, "solana.org/token.balance@^1", "solana.org/token.transfer@^1");
        let report = catalog.compile_implementation(&text).map(|_| ()).unwrap_err();

        assert!(report.codes().contains(&Code::InvalidValue));
    }
}

#[cfg(test)]
mod computed_tests {
    use intents_spec::{BinaryNode, BinaryOp, ComputeNode, Implementation, Index, ValueRef};

    use crate::diagnostic::Code;
    use crate::test_support::{edit, publishers};

    const QUOTE: &str =
        include_str!("../../../../../definitions/solana.org/compiled/interfaces/multisig/propose/quote.json");
    const SQUADS_QUOTE: &str =
        include_str!("../../../../../definitions/solana.org/compiled/implementations/squads/v4/propose/quote.json");

    #[test]
    fn compiles_a_computed_output_as_nodes_in_post_order() {
        let mut catalog = publishers();
        catalog.compile_interface(QUOTE).unwrap();
        let compiled = catalog.compile_implementation(SQUADS_QUOTE).unwrap();
        let implementation = Implementation::parse(&compiled.bytes).unwrap();
        let nodes: Vec<ComputeNode> =
            implementation.compute_nodes().unwrap().iter().map(|node| node.node().unwrap()).collect();

        let add = BinaryNode { op: BinaryOp::Add, left: Index::new(0), right: Index::new(1) };

        assert_eq!(implementation.computed_outputs().unwrap(), [Index::new(2)]);
        assert!(matches!(nodes[0], ComputeNode::Field { offset, .. } if offset.get() == 78));
        assert!(matches!(nodes[1], ComputeNode::Value { .. }));
        assert_eq!(nodes[2], ComputeNode::binary(add));
        assert_eq!(nodes.len(), 3);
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
        let Some(BinaryNode { right, .. }) = nodes.last().unwrap().node().unwrap().as_binary() else {
            panic!("an equals")
        };
        let ComputeNode::Value { value, .. } = nodes[usize::from(right)].node().unwrap() else { panic!("a value") };

        Ok(value)
    }

    #[test]
    fn an_all_digit_address_in_an_expression_is_an_address() {
        let system_program = compared_literal("11111111111111111111111111111111").unwrap();
        let wrapped_sol = compared_literal("So11111111111111111111111111111111111111112").unwrap();

        assert!(matches!(system_program, ValueRef::ImplementationAddress(_)));
        assert!(matches!(wrapped_sol, ValueRef::ImplementationAddress(_)));
    }

    #[test]
    fn an_integer_of_at_most_31_digits_is_an_integer() {
        let value = compared_literal("9999999999999999999999999999999").unwrap();

        assert!(value.implementation_literal().is_some());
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
