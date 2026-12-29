//! Compiles the definitions and the example intents, and holds accounts for the engine to read.

use std::collections::HashMap;

use intents_compiler::Catalog;
use intents_spec::Address;

use crate::{AccountData, Chain, Payers, Recipe, Resolution};

pub(crate) const TOKEN_TRANSFER: &str =
    include_str!("../../../../definitions/solana.org/compiled/interfaces/token/transfer.json");
pub(crate) const SYSTEM_TRANSFER: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/system/token/transfer.json");
pub(crate) const SPL_TOKEN_TRANSFER: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/splToken/transfer.json");
pub(crate) const TOKEN_2022_TRANSFER: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/token2022/transfer.json");

pub(crate) const INTENT_SYSTEM_TRANSFER: &str = include_str!("../../../../fixtures/intents/system-transfer.json");
pub(crate) const INTENT_SPL_TRANSFER: &str = include_str!("../../../../fixtures/intents/spl-token-transfer.json");
pub(crate) const INTENT_TOKEN_2022_TRANSFER: &str =
    include_str!("../../../../fixtures/intents/token-2022-transfer.json");

pub(crate) const FROM: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
pub(crate) const TO: &str = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
pub(crate) const FEE_PAYER: &str = "5ZWj7a1f8tWkjBESHKgrLmXshuXxqeY9SYcfbshpAqPG";
pub(crate) const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
pub(crate) const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub(crate) const TOKEN_2022_PROGRAM: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
pub(crate) const ASSOCIATED_TOKEN_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

pub(crate) fn address(text: &str) -> Address {
    let address: solana_address::Address = text.parse().unwrap();

    Address(address.to_bytes())
}

/// Two inflows to `owner` of `mint`, where `amount` limits an outflow and a delegation.
const CHAIN_INTERFACE: &str = r#"{
  "spec": "intents@1",
  "kind": "interface",
  "id": "chewing.glass/test.chain",
  "version": "1.0.0",
  "inputs": [
    { "name": "owner", "type": "address", "signer": true },
    { "name": "other", "type": "address" },
    { "name": "mint", "type": "mint" },
    { "name": "amount", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } },
    { "name": "low", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } },
    { "name": "high", "type": "u64", "display": { "amount": { "mint": "{inputs.mint}" } } }
  ],
  "outputs": [],
  "display": "{inputs.owner} {inputs.other} {inputs.amount} {inputs.mint} {inputs.low} {inputs.high}",
  "measuredOutputs": [
    { "name": "received", "type": "u64" },
    { "name": "spent", "type": "u64" },
    { "name": "otherReceived", "type": "u64" },
    { "name": "unbound", "type": "u64" }
  ],
  "postConditions": [
    { "outflow": { "from": "{inputs.owner}", "mint": "{inputs.mint}", "max": "{inputs.amount}" } },
    { "outflow": { "from": "{inputs.other}", "mint": "{inputs.mint}", "max": "{inputs.high}" } },
    {
      "delegates": {
        "from": "{inputs.owner}",
        "mint": "{inputs.mint}",
        "to": "{inputs.other}",
        "max": "{inputs.amount}"
      }
    },
    { "inflow": { "to": "{inputs.owner}", "mint": "{inputs.mint}", "min": "{inputs.high}" } },
    { "inflow": { "to": "{inputs.owner}", "mint": "{inputs.mint}", "min": "{inputs.low}" } }
  ]
}"#;

const CHAIN_IMPLEMENTATION: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/test-chain",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/test.chain@^1",
  "message": "{inputs.owner} {inputs.other} {inputs.amount} of {inputs.mint}, {inputs.low} to {inputs.high}",
  "recipe": { "kind": "remote", "url": "https://example.invalid/chain", "returns": "instructions" },
  "measured": {
    "received": { "delta": { "owner": "{inputs.owner}", "mint": "{inputs.mint}" } },
    "spent": { "delta": { "owner": "{inputs.owner}", "mint": "{inputs.mint}", "direction": "decrease" } },
    "otherReceived": { "delta": { "owner": "{inputs.other}", "mint": "{inputs.mint}" } }
  },
  "postConditions": [{ "invokesOnly": ["11111111111111111111111111111111"] }]
}"#;

/// The three documents of one intent, compiled.
pub(crate) struct Compiled {
    pub(crate) interface: Vec<u8>,
    pub(crate) implementation: Vec<u8>,
    pub(crate) intent: Vec<u8>,
    payer: Address,
}

impl Compiled {
    pub(crate) fn compile(implementation: &str, intent: &str) -> Self {
        Self::compile_with_interface(TOKEN_TRANSFER, implementation, intent)
    }

    pub(crate) fn compile_with_interface(interface: &str, implementation: &str, intent: &str) -> Self {
        let mut catalog = Catalog::default()
            .with_publisher("solana.org", Address([7; 32]))
            .with_publisher("chewing.glass", Address([9; 32]))
            .compile_every_read_interface(std::path::Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../definitions"
            )));
        let interface = catalog.compile_interface(interface).unwrap().bytes.clone();
        let implementation = catalog.compile_implementation(implementation).unwrap().bytes.clone();

        let intent = catalog.compile_intent(intent).unwrap().bytes;

        Self { interface, implementation, intent, payer: address(FEE_PAYER) }
    }

    /// `owner` is `FROM`, `other` is `TO`, `mint` is `USDC`, and the amounts are 9, 5 and 7.
    pub(crate) fn chain() -> Self {
        Self::chain_of(CHAIN_IMPLEMENTATION)
    }

    /// [`Self::chain`] with a static recipe that measures `unbound` as the `u64` at the start of the
    /// owner's account.
    pub(crate) fn chain_with_field() -> Self {
        let remote = r#"{ "kind": "remote", "url": "https://example.invalid/chain", "returns": "instructions" }"#;
        let recipe = r#"{
    "kind": "static",
    "accounts": [{ "name": "owner", "address": "{inputs.owner}" }],
    "instructions": [{ "program": "11111111111111111111111111111111", "accounts": ["owner"], "data": [] }]
  }"#;
        let system = "11111111111111111111111111111111";
        let field = format!(
            r#""unbound": {{ "field": {{ "account": "{{accounts.owner}}", "owner": "{system}", "offset": "0" }} }},
    "received""#
        );

        Self::chain_of(&CHAIN_IMPLEMENTATION.replace(remote, recipe).replacen(r#""received""#, &field, 1))
    }

    fn chain_of(implementation: &str) -> Self {
        let intent = format!(
            r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/test.chain@^1",
                 "implementation": "chewing.glass/test-chain@^1",
                 "inputs": {{ "owner": "{FROM}", "other": "{TO}", "mint": "{USDC}", "amount": "9", "low": "5",
                             "high": "7" }} }}"#
        );

        Self::compile_with_interface(CHAIN_INTERFACE, implementation, &intent)
    }

    /// An implementation with an own input, which a read of the interface fills, and `intent`.
    pub(crate) fn with_own_input(intent: &str) -> Self {
        Self::of_routed_transfer(&own_input_fixture("transfer"), intent)
    }

    /// `implementation` of the routed transfer interface of `fixtures/implementation-inputs`.
    pub(crate) fn of_routed_transfer(implementation: &str, intent: &str) -> Self {
        let fixture = own_input_fixture;
        let mut catalog = Catalog::default()
            .with_publisher("solana.org", Address([7; 32]))
            .with_publisher("chewing.glass", Address([9; 32]));
        catalog.compile_interface(&fixture("route-interface")).unwrap();
        catalog.compile_implementation(&fixture("route")).unwrap();
        let interface = catalog.compile_interface(&fixture("transfer-interface")).unwrap().bytes.clone();
        let implementation = catalog.compile_implementation(implementation).unwrap().bytes.clone();
        let intent = catalog.compile_intent(intent).unwrap().bytes;

        Self { interface, implementation, intent, payer: address(FEE_PAYER) }
    }

    /// `FEE_PAYER` pays both the fee and the rent.
    pub(crate) fn recipe(&self) -> Result<Recipe<'_>, crate::EngineError> {
        Recipe::parse(
            &self.interface,
            &self.implementation,
            &self.intent,
            Payers { fee: &self.payer, rent: &self.payer },
        )
    }
}

/// A document of `fixtures/implementation-inputs`.
pub(crate) fn own_input_fixture(name: &str) -> String {
    let path = format!("{}/../../../fixtures/implementation-inputs/{name}.json", env!("CARGO_MANIFEST_DIR"));

    std::fs::read_to_string(path).unwrap()
}

/// Accounts by address, as the service's cache holds them.
#[derive(Default)]
pub(crate) struct MapChain {
    accounts: HashMap<Address, (Address, Vec<u8>)>,
}

impl MapChain {
    pub(crate) fn insert(&mut self, address: Address, owner: Address, data: Vec<u8>) {
        self.accounts.insert(address, (owner, data));
    }
}

impl Chain for MapChain {
    fn account(&self, address: &Address) -> Option<AccountData<'_>> {
        self.accounts.get(address).map(|(owner, data)| AccountData { owner, data, lamports: 1_000_000 })
    }
}

/// An SPL Token mint with 6 decimals. The decimals are byte 44.
pub(crate) fn mint_data(decimals: u8) -> Vec<u8> {
    let mut data = vec![0; 82];
    data[44] = decimals;

    data
}

pub(crate) struct Resolved<'a> {
    pub(crate) recipe: Recipe<'a>,
    /// The calls that returned `Missing`, each one `getMultipleAccounts` for the service.
    pub(crate) fetches: usize,
}

/// Resolves as the service does: each `Missing` answer is one fetch from `source` into `chain`.
pub(crate) fn resolve_with_fetches<'a>(
    mut recipe: Recipe<'a>,
    chain: &mut MapChain,
    source: &MapChain,
) -> Resolved<'a> {
    let mut fetches = 0usize;

    while let Resolution::Missing(missing) = recipe.resolve(chain).unwrap() {
        fetches = fetches.saturating_add(1);
        assert!(fetches <= 4, "resolution does not converge");

        for address in missing.addresses() {
            let (owner, data) = source.accounts[address].clone();
            chain.insert(*address, owner, data);
        }
    }

    Resolved { recipe, fetches }
}

/// The addresses that a resolve asks for.
pub(crate) fn missing_of(resolution: Resolution<'_>) -> Vec<Address> {
    match resolution {
        Resolution::Missing(missing) => missing.addresses().copied().collect(),
        Resolution::Complete => Vec::new(),
    }
}

/// The data of each instruction, joined.
pub(crate) fn data_of<C: Chain>(instruction: &crate::BuiltInstruction<'_, C>) -> Vec<u8> {
    instruction.data().map(|bytes| bytes.unwrap().as_slice().to_vec()).collect::<Vec<_>>().concat()
}

pub(crate) fn accounts_of<'r, C: Chain>(instruction: &crate::BuiltInstruction<'r, C>) -> Vec<crate::BuiltAccount<'r>> {
    instruction.accounts().map(|account| account.unwrap()).collect()
}

pub(crate) fn find_ata(owner: &str, mint: &str, token_program: &str) -> Address {
    let seeds = [address(owner).0, address(token_program).0, address(mint).0];
    let program = solana_address::Address::new_from_array(address(ASSOCIATED_TOKEN_PROGRAM).0);
    let (found, _) = solana_address::Address::find_program_address(&seeds.each_ref().map(|seed| &seed[..]), &program);

    Address(found.to_bytes())
}
