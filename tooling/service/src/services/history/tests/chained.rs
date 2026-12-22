//! The JSON of a landed flow where a stake spends what a swap received.

use intents_compiler::{Catalog, CompiledIntent};
use intents_planner::REGISTRY_PROGRAM;
use intents_registry_client::{
    name_hash, organization_address, IMPLEMENTATION_DISCRIMINATOR, INTERFACE_DISCRIMINATOR, ORGANIZATION_DISCRIMINATOR,
    VERSION_DOCUMENT_OFFSET,
};
use intents_spec::invocation::execute_args::{AccountCount, ExecuteArgsView, StepView};
use intents_spec::wire::DocumentKind;

use super::super::render::version;
use super::*;

const ORGANIZATION: &str = "chewing.glass";
const SWAP_THEN_STAKE: &str = r#"{
  "spec": "intents@1",
  "kind": "plan",
  "payers": { "fee": "5tzFkiKscXHK5ZXCGbXZxdw7gTjjD1mBwuoFbhUvuAi9" },
  "intents": [
    {
      "interface": "chewing.glass/token.swap@^2",
      "implementation": "chewing.glass/orca.whirlpools.swap.toSol@^2",
      "inputs": {
        "owner": "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM",
        "sell": "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
        "buy": "11111111111111111111111111111111",
        "amount": "100000000",
        "minOut": "500000000",
        "pool": "Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE"
      }
    },
    {
      "interface": "chewing.glass/stake.liquid@^2",
      "implementation": "chewing.glass/splStakePool.liquid@^2",
      "inputs": {
        "owner": "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM",
        "pool": "Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb",
        "amount": { "from": { "intent": 0, "output": "received" } },
        "minOut": "400000000"
      }
    }
  ]
}"#;

fn catalog() -> Catalog {
    let definitions = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass"));
    let read = |path: &str| std::fs::read_to_string(definitions.join(path)).unwrap();
    let publisher = organization_address(ORGANIZATION).unwrap();
    let mut catalog = Catalog::default()
        .with_publisher(ORGANIZATION, publisher)
        .compile_read_interfaces(&definitions.join("interfaces"))
        .compile_read_implementations(&definitions.join("implementations"));

    for path in ["interfaces/token/swap.json", "interfaces/stake/liquid.json"] {
        catalog.compile_interface(&read(path)).unwrap();
    }

    for path in ["implementations/orca/whirlpools/swap/toSol.json", "implementations/splStakePool/liquid.json"] {
        catalog.compile_implementation(&read(path)).unwrap();
    }

    catalog
}

fn step<'i>(intent: &'i CompiledIntent<'_>, accounts: &'i [u8]) -> StepView<'i> {
    StepView {
        intent: &intent.bytes,
        outputs: &[],
        bumps: &[],
        builder_bumps: &[],
        rent_cap: 0,
        accounts,
        chain_len: AccountCount::default(),
        supplied: &[],
        nested_calls: &[],
        builder_program_data: AccountCount::default(),
        chained: (!intent.chained.is_empty()).then_some(&intent.chained[..]),
    }
}

/// The account of `chewing.glass`: the discriminator, the authority, the name's hash, the name's
/// length, and the name in 64 bytes.
fn organization_account() -> Account {
    let mut data = ORGANIZATION_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&[0; 32]);
    data.extend_from_slice(&name_hash(ORGANIZATION));
    data.push(u8::try_from(ORGANIZATION.len()).unwrap());
    let mut name = [0; 64];
    name[..ORGANIZATION.len()].copy_from_slice(ORGANIZATION.as_bytes());
    data.extend_from_slice(&name);

    Account { owner: REGISTRY_PROGRAM, data, lamports: 1 }
}

/// The version account of the interface, then of the implementation.
fn versions(intent: &CompiledIntent<'_>) -> [(Address, Account); 2] {
    let parsed = intents_spec::Intent::parse(&intent.bytes).unwrap();
    let account = |kind, id, discriminator: [u8; 8], document: &[u8]| {
        let mut data = discriminator.to_vec();
        data.resize(VERSION_DOCUMENT_OFFSET, 0);
        data.extend_from_slice(document);

        (version(kind, id).address().unwrap(), Account { owner: REGISTRY_PROGRAM, data, lamports: 1 })
    };

    [
        account(DocumentKind::Interface, parsed.interface(), INTERFACE_DISCRIMINATOR, &intent.interface.bytes),
        account(
            DocumentKind::Implementation,
            parsed.implementation(),
            IMPLEMENTATION_DISCRIMINATOR,
            &intent.implementation.bytes,
        ),
    ]
}

/// The intent states zero for the amount. The history gives the reference that the plan held.
#[test]
fn a_chained_input_is_the_reference_of_its_request() {
    let catalog = catalog();
    let compiled = catalog.compile_plan(SWAP_THEN_STAKE).unwrap().intents;
    // Each step names two index accounts, which no text reads, then its two versions.
    let positions = [[0, 0, 1, 2], [0, 0, 3, 4]];
    let versions: Vec<(Address, Account)> = compiled.iter().flat_map(versions).collect();
    let unread = [Address([1; 32]); 4];
    let addresses: Vec<Address> = unread.into_iter().chain(versions.iter().map(|(address, _)| *address)).collect();
    let execute = ExecuteArgsView {
        steps: compiled.iter().zip(&positions).map(|(intent, accounts)| step(intent, accounts)).collect(),
        expires_at: 0,
        issued_at: 0,
        principal: None,
        relay_fee: None,
        guards: Vec::new(),
        labels: None,
    };
    let data = execute.instruction_data().unwrap();
    let calls = LandedCall::parse(&data, &addresses).unwrap();
    let mut accounts = AccountMap::default();
    accounts.insert_fetched(&[organization_address(ORGANIZATION).unwrap()], vec![Some(organization_account())]);
    for (address, account) in versions {
        accounts.insert_fetched(&[address], vec![Some(account)]);
    }

    let requested: Value = serde_json::from_str(SWAP_THEN_STAKE).unwrap();
    assert_eq!(calls.len(), 2);

    for (call, requested) in calls.iter().zip(requested["intents"].as_array().unwrap()) {
        let intent = intent_json(call, Err(String::new()), &accounts, false);

        assert_eq!(intent["inputs"], requested["inputs"], "{intent}");
    }
}
