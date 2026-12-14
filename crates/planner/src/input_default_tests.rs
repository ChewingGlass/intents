//! An intent that leaves out `demo/lamports.send`'s `level` plans with the interface's default, and
//! its signed text prints the value.

use sdp_intents_compiler::Catalog;
use sdp_intents_spec::Address;

use crate::test_support::{account, chain_of, request, Compiled, SCRATCH};
use crate::{Account, Plan, Planner, SimulationResult, Step};

const ORGANIZATION: &str = "demo";
const VAULT: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const RECIPIENT: &str = "9aBcGQ7GmCAqXyJTHWqqMtDGvmx6GDDa4AmBfDNwzVuL";
const FEE_PAYER: &str = "5ZWj7a1f8tWkjBESHKgrLmXshuXxqeY9SYcfbshpAqPG";
const INTERFACE: &str = r#"{
  "spec": "sdp-intents@2",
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
const IMPLEMENTATION: &str = r#"{
  "spec": "sdp-intents@2",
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

/// The documents of a `demo/lamports.send` intent with `inputs`.
fn send(inputs: &str) -> Compiled {
    let organization = sdp_intents_registry_client::organization_address(ORGANIZATION).unwrap();
    let mut catalog = Catalog::default().with_publisher(ORGANIZATION, organization);
    let interface = catalog.compile_interface(INTERFACE).unwrap().bytes.clone();
    let implementation = catalog.compile_implementation(IMPLEMENTATION).unwrap().bytes.clone();
    let intent = format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "demo/lamports.send@^1",
            "implementation": "demo/demo.lamports.send@^1", "inputs": {{ {inputs}, "amount": "1000" }} }}"#
    );
    let intent = catalog.compile_intent(&intent).unwrap().bytes;

    Compiled::new(interface, implementation, intent, account(FEE_PAYER))
}

/// The vault and the fee payer hold lamports and no data.
fn answer(address: &Address) -> Option<Account> {
    match *address {
        known if known == account(FEE_PAYER) || known == account(VAULT) => {
            Some(Account { owner: Address::default(), lamports: 1_000_000_000, data: Vec::new() })
        }
        _ => None,
    }
}

/// Runs the planner to its plan. The simulation leaves every observed account as it was.
fn plan(documents: &Compiled) -> Plan {
    let request = request(&[documents], 0);
    let mut planner = Planner::new(&request, SCRATCH).unwrap();
    let mut accounts = chain_of(ORGANIZATION);

    loop {
        match planner.next(&accounts).unwrap() {
            Step::Fetch(addresses) => {
                let fetched = addresses.iter().map(answer).collect();
                accounts.insert_fetched(&addresses, fetched);
            }
            Step::Simulate(simulation) => {
                let observed = simulation.observe.iter().map(answer).collect();
                let result = SimulationResult {
                    accounts: observed,
                    units_consumed: Some(30_000),
                    ..SimulationResult::default()
                };

                planner.simulated(result).unwrap();
            }
            Step::Done(plan) => return *plan,
            Step::Call(_) | Step::Shield(_) => panic!("a static recipe calls no endpoint"),
        }
    }
}

#[test]
fn an_omitted_input_plans_with_its_default_and_the_text_prints_it() {
    let plan = plan(&send(&format!(r#""vault": "{VAULT}", "recipient": "{RECIPIENT}""#)));

    assert!(plan.message.contains("at level 0 "), "{}", plan.message);
}

#[test]
fn a_stated_input_plans_with_the_stated_value() {
    let plan = plan(&send(&format!(r#""vault": "{VAULT}", "recipient": "{RECIPIENT}", "level": "1""#)));

    assert!(plan.message.contains("at level 1 "), "{}", plan.message);
}
