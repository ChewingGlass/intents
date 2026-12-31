//! The recipe: a static list of instructions, a builder call, a remote endpoint, a shielded spend, or a
//! read.

use intents_spec::wire::{Accounts, ImplementationAddresses, Segments};
use intents_spec::{AccountRole, AccountV1, DocumentRefV1, InstructionV1, OutputAccountV1, SegmentV1, ShieldedV1};
use intents_spec::{AddressSource, BaseType, RecipeKind, ShieldedProtocol, ValueType};
use intents_spec::{Index, Range};

use super::accounts::Table;
use super::Build;
use crate::circuit::PROTOCOLS;
use crate::diagnostic::{Code, Diagnostic};
use crate::encoding::Shape;
use crate::reader::{list, named, Node, Object};
use crate::suggest::unknown;

/// A remote recipe's kind follows from what the endpoint `RETURNS`.
const KINDS: [(&str, RecipeKind); 5] = [
    ("static", RecipeKind::Static),
    ("program", RecipeKind::Program),
    ("remote", RecipeKind::Remote),
    ("shielded", RecipeKind::Shielded),
    ("read", RecipeKind::Read),
];

pub(crate) const RETURNS: [(&str, RecipeKind); 3] = [
    ("instructions", RecipeKind::Remote),
    ("transaction", RecipeKind::RemoteTransaction),
    ("outputs", RecipeKind::RemoteOutputs),
];

pub(super) struct Recipe {
    pub(super) kind: RecipeKind,
    pub(super) url: Vec<u8>,
    /// Set for a shielded recipe.
    pub(super) shielded: Option<ShieldedV1>,
}

impl Build<'_, '_> {
    pub(super) fn read_recipe(&mut self, node: &Node<'_>) -> Option<Recipe> {
        let mut object = node.object(self.sink)?;
        let kind_node = object.required("kind", self.sink)?;

        let recipe = named(&kind_node, &KINDS, "recipe kinds", self.sink).and_then(|kind| match kind {
            RecipeKind::Static => self.read_static(&mut object),
            RecipeKind::Program => self.read_program(&mut object),
            RecipeKind::Remote | RecipeKind::RemoteTransaction | RecipeKind::RemoteOutputs => {
                self.read_remote(&mut object)
            }
            RecipeKind::Shielded => self.read_shielded(&mut object),
            RecipeKind::Read => self.read_static_read(&mut object),
        });
        object.finish(self.sink);

        recipe
    }

    fn read_static(&mut self, object: &mut Object<'_>) -> Option<Recipe> {
        if let Some(accounts) = object.required("accounts", self.sink) {
            self.read_accounts_derived_last(&accounts);
        }

        let instructions =
            object.required("instructions", self.sink).and_then(|instructions| instructions.array(self.sink));
        instructions?.iter().for_each(|instruction| self.read_instruction(instruction));

        if let Some(outputs) = object.field("outputs") {
            self.read_output_accounts(&outputs);
        }

        self.require_output_accounts(object.pointer());

        Some(Recipe { kind: RecipeKind::Static, url: Vec::new(), shielded: None })
    }

    /// `{ "url": "…", "returns": "instructions" | "transaction" | "outputs", "accounts": { … }, "outputs": { … } }`.
    /// The accounts and the output accounts are optional. They pin what the endpoint must not choose,
    /// such as the share mint or a provider's receiving wallet. An endpoint that returns `outputs`
    /// answers a read interface.
    fn read_remote(&mut self, object: &mut Object<'_>) -> Option<Recipe> {
        let url =
            object.required("url", self.sink).and_then(|url| url.str(self.sink).map(|url| url.as_bytes().to_vec()));
        let returns =
            object.required("returns", self.sink).and_then(|returns| named(&returns, &RETURNS, "returns", self.sink));

        if let Some(accounts) = object.field("accounts") {
            self.read_accounts(&accounts, Table::Static);
        }

        if let Some(outputs) = object.field("outputs") {
            self.read_output_accounts(&outputs);
        }

        Some(Recipe { kind: returns?, url: url?, shielded: None })
    }

    /// `{ "protocol", "pool", "circuit", "accounts", "notes", "deposits", "withdrawals" }`. The first
    /// account is the spender, whose notes the spend consumes. Each entry is stored as an instruction
    /// of the pool, notes first, so the account sources and segments of a static recipe apply to it.
    fn read_shielded(&mut self, object: &mut Object<'_>) -> Option<Recipe> {
        let protocol =
            object.required("protocol", self.sink).and_then(|node| named(&node, &PROTOCOLS, "protocols", self.sink));
        let pool = object.required("pool", self.sink).and_then(|pool| self.read_literal_address(&pool));
        let circuit = object.required("circuit", self.sink);

        if let Some(accounts) = object.required("accounts", self.sink) {
            self.read_accounts(&accounts, Table::Static);
        }

        if self.account_names.first().map(String::as_str) != Some("spender") {
            self.sink.push(
                Diagnostic::new(
                    Code::MissingKey,
                    &format!("{}/accounts/0", object.pointer()),
                    "the first account is not `spender`",
                )
                .help("name the account whose notes the spend consumes `spender`, and list it first"),
            );
        }

        let pool = self.program_account(pool?, "pool", object.pointer())?;
        let entries = [ShieldedList::NOTES, ShieldedList::DEPOSITS, ShieldedList::WITHDRAWALS]
            .map(|list| self.read_shielded_list(object, list, pool));

        if entries.iter().all(|count| *count == 0) {
            self.sink.push(
                Diagnostic::new(Code::MissingKey, object.pointer(), "the spend creates no note and moves nothing")
                    .help("list at least one of `notes`, `deposits`, and `withdrawals`"),
            );
        }

        let protocol = protocol?;
        let circuit = circuit.and_then(|circuit| self.read_circuit(&circuit, protocol));
        let [_, deposits, withdrawals] = entries;
        let doc = ShieldedV1 {
            protocol: protocol.into(),
            deposits: self.fit(deposits, object.pointer(), "deposits")?,
            withdrawals: self.fit(withdrawals, object.pointer(), "withdrawals")?,
            circuit: circuit?,
        };

        Some(Recipe { kind: RecipeKind::Shielded, url: Vec::new(), shielded: Some(doc) })
    }

    /// The entries of one list, each stored as an instruction of the pool. Returns how many it read.
    fn read_shielded_list(&mut self, object: &mut Object<'_>, list: ShieldedList, pool: Index<Accounts>) -> usize {
        let entries = object.field(list.key).and_then(|entries| entries.array(self.sink)).unwrap_or_default();
        entries.iter().for_each(|entry| self.read_shielded_entry(entry, list, pool));

        entries.len()
    }

    /// `chewing.glass/privacyRings.confidential@1.0.0`: a circuit of the recipe's protocol, at its exact
    /// version.
    fn read_circuit(&mut self, node: &Node<'_>, protocol: ShieldedProtocol) -> Option<DocumentRefV1> {
        let pinned = node.str(self.sink)?;
        let range = crate::id::IdRange::parse(pinned).ok();
        let Some(circuit) = range.as_ref().and_then(|range| self.catalog.circuit(range)) else {
            self.sink.push(
                Diagnostic::new(Code::UnknownReference, &node.pointer, format!("no circuit `{pinned}` is defined"))
                    .help(format!(
                        "name a circuit at its exact version. The defined circuits are {}",
                        list(&self.catalog.circuit_ids())
                    )),
            );

            return None;
        };

        if circuit.protocol != protocol {
            self.sink.push(Diagnostic::new(
                Code::InvalidValue,
                &node.pointer,
                format!("`{pinned}` is a circuit of another protocol than the recipe's"),
            ));

            return None;
        }

        Some(DocumentRefV1 { id: circuit.document_id, name: self.pool.add(circuit.id.name.as_bytes()) })
    }

    /// `{ "owner": "recipient", "asset": { … }, "amount": { … }, "data": [ … ] }` for a note, and the
    /// same with `from` or `to` and no data for a deposit or a withdrawal. The asset is an `address`
    /// segment and the amount a `u64le` segment.
    fn read_shielded_entry(&mut self, node: &Node<'_>, list: ShieldedList, pool: Index<Accounts>) {
        let Some(mut object) = node.object(self.sink) else {
            return;
        };
        let pointer = object.pointer().to_owned();
        let account = object.required(list.account, self.sink).and_then(|account| self.account_by_name(&account));
        let asset = object.required("asset", self.sink);
        let amount = object.required("amount", self.sink);
        let data = match list.has_data {
            true => object.field("data").and_then(|data| data.array(self.sink)).unwrap_or_default(),
            false => Vec::new(),
        };
        object.finish(self.sink);

        if list.key == ShieldedList::DEPOSITS.key && account.is_some_and(|account| u8::from(account) != 0) {
            self.sink.push(
                Diagnostic::new(
                    Code::InvalidValue,
                    &format!("{pointer}/from"),
                    "a deposit comes from another account than the spender",
                )
                .help("the spender signs the spend, so a deposit comes `from` the `spender`"),
            );
        }

        let visible = self.accounts.len();
        let nodes: Vec<Option<Node<'_>>> = [asset, amount].into_iter().chain(data.into_iter().map(Some)).collect();
        let segments: Option<Vec<SegmentV1>> = nodes
            .iter()
            .map(|segment| segment.as_ref().and_then(|segment| self.read_segment(segment, visible, false)))
            .collect();

        let (Some(account), Some(segments)) = (account, segments) else {
            return;
        };

        let first_account = self.instruction_accounts.len();
        self.instruction_accounts.push(account);

        let accounts = self.range(first_account, self.instruction_accounts.len(), &pointer, "instruction accounts");

        if let (Some(accounts), Some(segments)) = (accounts, self.push_segments(segments, &pointer)) {
            self.instructions.push(InstructionV1 { program: pool, accounts, segments });
        }
    }

    /// The builder call is one instruction, which passes every implementation account, in order, to the
    /// builder program. An output account pins an output that the builder returns, so the service
    /// knows its address before the build, such as the share mint whose decimals an amount takes.
    fn read_program(&mut self, object: &mut Object<'_>) -> Option<Recipe> {
        let program = object.required("program", self.sink).and_then(|program| self.read_literal_address(&program));

        if let Some(accounts) = object.required("accounts", self.sink) {
            self.read_accounts(&accounts, Table::Builder);
        }

        if let Some(outputs) = object.field("outputs") {
            self.read_output_accounts(&outputs);
        }

        let account_count = self.accounts.len();
        let data = object.required("data", self.sink).and_then(|data| data.array(self.sink));
        let segments: Vec<SegmentV1> =
            data?.iter().filter_map(|segment| self.read_segment(segment, account_count, true)).collect();

        let pointer = object.pointer().to_owned();
        let first_account = self.instruction_accounts.len();
        let indexes: Vec<Index<Accounts>> = (0..account_count)
            .map(|index| self.fit(index, &pointer, "accounts").map(Index::new))
            .collect::<Option<_>>()?;
        self.instruction_accounts.extend(indexes);

        let program = self.program_account(program?, "program", &pointer)?;
        let instruction = InstructionV1 {
            program,
            accounts: self.range(first_account, self.instruction_accounts.len(), &pointer, "instruction accounts")?,
            segments: self.push_segments(segments, &pointer)?,
        };
        self.instructions.push(instruction);

        Some(Recipe { kind: RecipeKind::Program, url: Vec::new(), shielded: None })
    }

    /// `{ "program": "…", "accounts": ["source", …], "data": [ … ] }`.
    fn read_instruction(&mut self, node: &Node<'_>) {
        let Some(mut object) = node.object(self.sink) else {
            return;
        };
        let program = object.required("program", self.sink).and_then(|program| {
            let text = program.str(self.sink)?.to_owned();

            self.read_literal_address(&program)
                .and_then(|address| self.program_account(address, &text, &program.pointer))
        });
        let accounts = object.required("accounts", self.sink).and_then(|accounts| accounts.array(self.sink));
        let data = object.required("data", self.sink).and_then(|data| data.array(self.sink));
        object.finish(self.sink);

        let indexes: Vec<Option<Index<Accounts>>> =
            accounts.unwrap_or_default().iter().map(|account| self.account_by_name(account)).collect();
        let all_accounts = self.accounts.len();
        let segments: Vec<SegmentV1> = data
            .unwrap_or_default()
            .iter()
            .filter_map(|segment| self.read_segment(segment, all_accounts, false))
            .collect();

        let (Some(program), Some(indexes)) = (program, indexes.into_iter().collect::<Option<Vec<_>>>()) else {
            return;
        };

        let first_account = self.instruction_accounts.len();
        self.instruction_accounts.extend(indexes);
        let accounts =
            self.range(first_account, self.instruction_accounts.len(), &node.pointer, "instruction accounts");

        if let (Some(accounts), Some(segments)) = (accounts, self.push_segments(segments, &node.pointer)) {
            self.instructions.push(InstructionV1 { program, accounts, segments });
        }
    }

    fn account_by_name(&mut self, node: &Node<'_>) -> Option<Index<Accounts>> {
        let name = node.str(self.sink)?;
        let index = self.account_names.iter().position(|known| known == name);

        if index.is_none() {
            let diagnostic =
                Diagnostic::new(Code::UnknownReference, &node.pointer, format!("no account is named `{name}`"));
            self.sink.push(diagnostic.help(unknown(name, &self.account_names, "accounts")));
        }

        self.fit(index?, &node.pointer, "accounts").map(Index::new)
    }

    /// The account of a program. A static account with the same address is used when there is one.
    fn program_account(
        &mut self,
        address: Index<ImplementationAddresses>,
        name: &str,
        pointer: &str,
    ) -> Option<Index<Accounts>> {
        let source = AddressSource::static_address(address);
        let existing = self.accounts.iter().position(|account| account.address() == Ok(source));

        let index = existing.unwrap_or_else(|| {
            let account = AccountV1::new(self.pool.add(name.as_bytes()), AccountRole::Readonly, source);
            self.push_account(name.to_owned(), account);

            self.accounts.len().saturating_sub(1)
        });

        self.fit(index, pointer, "accounts").map(Index::new)
    }

    fn push_segments(&mut self, segments: Vec<SegmentV1>, pointer: &str) -> Option<Range<Segments>> {
        let first = self.segments.len();
        self.segments.extend(segments);

        self.range(first, self.segments.len(), pointer, "segments")
    }

    /// A static recipe has no other source for an output, so a plan and `execute` refuse the
    /// implementation when an output account is absent. This holds for an optional output too.
    fn require_output_accounts(&mut self, pointer: &str) {
        let is_bound = |index: usize| self.output_accounts.iter().any(|bound| usize::from(bound.output) == index);
        let unbound = self
            .schema
            .outputs
            .iter()
            .enumerate()
            .filter(|(index, _)| !is_bound(*index))
            .map(|(_, output)| match is_one_address(output.shape) {
                true => Diagnostic::new(
                    Code::MissingKey,
                    pointer,
                    format!("the static recipe does not bind the output `{}`", output.name),
                )
                .help("name the account that is the output, such as `\"outputs\": { \"liquidMint\": \"mint\" }`"),
                false => Diagnostic::new(
                    Code::WrongType,
                    pointer,
                    format!(
                        "a static recipe cannot give the output `{}`. A static recipe binds each output to an account, and this output is not one address",
                        output.name
                    ),
                )
                .help("use a program recipe, or remove the output from the interface"),
            })
            .collect::<Vec<_>>();

        unbound.into_iter().for_each(|diagnostic| self.sink.push(diagnostic));
    }

    /// `{ "shareMint": "shareMint" }`: each output comes from an account of the table.
    fn read_output_accounts(&mut self, node: &Node<'_>) {
        let Some(entries) = node.entries(self.sink) else { return };

        let output_accounts: Vec<OutputAccountV1> = entries
            .into_iter()
            .filter_map(|(output, account)| {
                let pointer = account.pointer;
                let output_index = self.schema.outputs.iter().position(|field| field.name == output);
                let one_address = output_index
                    .and_then(|index| self.schema.outputs.get(index))
                    .is_none_or(|field| is_one_address(field.shape));
                let account_index =
                    account.value.as_str().and_then(|name| self.account_names.iter().position(|known| known == name));

                if output_index.is_none() {
                    self.sink.push(
                        Diagnostic::new(
                            Code::UnknownReference,
                            &pointer,
                            format!("the interface has no output `{output}`"),
                        )
                        .at_key(),
                    );
                }

                if account_index.is_none() {
                    self.sink.push(Diagnostic::new(
                        Code::UnknownReference,
                        &pointer,
                        "this names no account of the table",
                    ));
                }

                if !one_address {
                    self.sink.push(Diagnostic::new(
                        Code::WrongType,
                        &pointer,
                        format!("output `{output}` is not one address, so no account binds it"),
                    ));
                }

                Some(OutputAccountV1 {
                    output: Index::new(crate::limits::fit_u8(output_index?, &pointer, "outputs", self.sink)?),
                    account: Index::new(crate::limits::fit_u8(account_index?, &pointer, "accounts", self.sink)?),
                })
            })
            .collect();

        self.output_accounts.extend(output_accounts);
    }
}

fn is_one_address(shape: Shape) -> bool {
    let ValueType { base, array } = shape.value_type;

    !array && !shape.optional && matches!(base, BaseType::Address | BaseType::Mint)
}

/// One list of a shielded recipe: its key, the key of its account, and whether its entries carry data.
#[derive(Clone, Copy)]
struct ShieldedList {
    key: &'static str,
    account: &'static str,
    has_data: bool,
}

impl ShieldedList {
    const NOTES: Self = Self { key: "notes", account: "owner", has_data: true };
    const DEPOSITS: Self = Self { key: "deposits", account: "from", has_data: false };
    const WITHDRAWALS: Self = Self { key: "withdrawals", account: "to", has_data: false };
}

#[cfg(test)]
mod tests {
    use crate::diagnostic::Code;
    use crate::test_support::{edit, one_line, publishers};

    const DEPOSIT: &str = include_str!("../../../../../definitions/solana.org/compiled/interfaces/vault/deposit.json");
    const KAMINO_DEPOSIT: &str =
        include_str!("../../../../../definitions/chewing.glass/compiled/implementations/kamino/vault/deposit.json");

    const LIQUID: &str = include_str!("../../../../../definitions/solana.org/compiled/interfaces/stake/liquid.json");
    const MARINADE: &str =
        include_str!("../../../../../definitions/chewing.glass/compiled/implementations/marinade/liquid.json");

    const MARINADE_QUOTE: &str =
        include_str!("../../../../../definitions/chewing.glass/compiled/implementations/marinade/liquid/quote.json");

    #[test]
    fn a_builder_binds_only_an_output_that_is_one_address() {
        let mut catalog = crate::test_support::with_reads(publishers());
        let interface = edit(
            &one_line(DEPOSIT),
            r#"{ "name": "shareMint", "type": "mint" }"#,
            r#"{ "name": "shareMint", "type": "mint" }, { "name": "fee", "type": "u64" }"#,
        );
        catalog.compile_interface(&interface).unwrap();

        let binds_fee = edit(
            &one_line(KAMINO_DEPOSIT),
            r#""shareMint": "shareMint" }"#,
            r#""shareMint": "shareMint", "fee": "vault" }"#,
        );
        let report = catalog.compile_implementation(&binds_fee).unwrap_err();

        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, Code::WrongType);
        assert_eq!(report.diagnostics[0].pointer, "/recipe/outputs/fee");
    }

    #[test]
    fn a_static_recipe_binds_every_output() {
        let mut catalog = crate::test_support::with_reads(publishers());
        catalog.compile_interface(LIQUID).unwrap();
        catalog.compile_implementation(MARINADE_QUOTE).unwrap();
        let output_account = r#""outputs": { "liquidMint": "mint" }"#;
        let unbound = edit(&one_line(MARINADE), output_account, r#""outputs": {}"#);

        let report = catalog.compile_implementation(&unbound).unwrap_err();

        assert_eq!(report.codes(), [Code::MissingKey]);
        assert_eq!(report.diagnostics[0].pointer, "/recipe");
        assert_eq!(report.diagnostics[0].message, "the static recipe does not bind the output `liquidMint`");
    }

    /// A static implementation of an interface that has an output of `output` type.
    fn static_recipe_with_output(output: &str) -> Result<(), crate::diagnostic::Report> {
        let mut catalog = publishers();
        let interface = format!(
            r#"{{ "spec": "intents@1", "kind": "interface", "id": "solana.org/test.outputs", "version": "1.0.0",
                 "inputs": [{{ "name": "first", "type": "address" }}],
                 "outputs": [{{ "name": "one", "type": "address" }}, {{ "name": "two", {output} }}],
                 "display": "Name {{inputs.first}}" }}"#
        );
        let implementation = r#"{ "spec": "intents@1", "kind": "implementation", "id": "solana.org/test.outputs.static",
            "version": "1.0.0", "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
            "implements": "solana.org/test.outputs@^1", "message": "name {inputs.first}",
            "recipe": { "kind": "static", "accounts": [{ "name": "first", "address": "{inputs.first}" }],
              "instructions": [{ "program": "11111111111111111111111111111111", "accounts": ["first"],
                                 "data": [{ "value": "00", "encoding": "hex" }] }],
              "outputs": { "one": "first" } } }"#;
        catalog.compile_interface(&interface).unwrap();

        catalog.compile_implementation(implementation).map(drop)
    }

    /// The planner and the registry's `execute` read every output of a static recipe from its
    /// account. So an output that no account binds is refused, even when it is optional.
    #[test]
    fn a_static_recipe_refuses_an_output_that_no_account_can_bind() {
        let not_addresses =
            [r#""type": "u64", "optional": true"#, r#""type": "u64""#, r#""type": "bool", "optional": true"#];

        for output in not_addresses {
            let report = static_recipe_with_output(output).unwrap_err();

            assert_eq!(report.codes(), [Code::WrongType], "{output}");
            assert_eq!(report.diagnostics[0].pointer, "/recipe", "{output}");
            assert!(
                report.diagnostics[0].message.starts_with("a static recipe cannot give the output `two`"),
                "{output}"
            );
        }

        let report = static_recipe_with_output(r#""type": "address""#).unwrap_err();
        assert_eq!(report.codes(), [Code::MissingKey]);
        assert_eq!(report.diagnostics[0].message, "the static recipe does not bind the output `two`");
    }
}
