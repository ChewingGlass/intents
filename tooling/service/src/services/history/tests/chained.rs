//! The JSON of a landed flow where a stake spends what a swap received.

use intents_compiler::{Catalog, CompiledIntent};
use intents_planner::REGISTRY_PROGRAM;
use intents_registry_client::{
    organization_address, organization_data, IMPLEMENTATION_DISCRIMINATOR, INTERFACE_DISCRIMINATOR,
    VERSION_DOCUMENT_OFFSET,
};
use intents_spec::invocation::execute_args::{AccountCount, ExecuteArgsView, StepView};
use intents_spec::wire::{DocumentIdV1, DocumentKind};

use super::*;

/// The swap is of chewing.glass, and the stake and both interfaces are of solana.org.
const ORGANIZATIONS: [&str; 2] = ["solana.org", "chewing.glass"];
const SWAP_THEN_STAKE: &str = r#"{
  "spec": "intents@1",
  "kind": "plan",
  "payers": { "fee": "5tzFkiKscXHK5ZXCGbXZxdw7gTjjD1mBwuoFbhUvuAi9" },
  "intents": [
    {
      "interface": "solana.org/token.swap@^2",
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
      "interface": "solana.org/stake.liquid@^2",
      "implementation": "solana.org/splStakePool.liquid@^2",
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
    let definitions = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions"));
    let read = |path: &str| std::fs::read_to_string(definitions.join(path)).unwrap();
    let mut catalog = ORGANIZATIONS
        .iter()
        .fold(Catalog::default(), |catalog, name| catalog.with_publisher(name, organization_address(name).unwrap()))
        .compile_read_definitions(definitions);

    for path in ["solana.org/compiled/interfaces/token/swap.json", "solana.org/compiled/interfaces/stake/liquid.json"] {
        catalog.compile_interface(&read(path)).unwrap();
    }

    for path in [
        "chewing.glass/compiled/implementations/orca/whirlpools/swap/toSol.json",
        "solana.org/compiled/implementations/splStakePool/liquid.json",
    ] {
        catalog.compile_implementation(&read(path)).unwrap();
    }

    catalog
}

fn step<'i>(intent: &'i CompiledIntent<'_>, accounts: &'i [u8]) -> StepView<'i> {
    StepView {
        intent: &intent.bytes,
        outputs: &[],
        builder_stated: &[],
        rent_cap: 0,
        accounts,
        chain_len: AccountCount::default(),
        supplied: &[],
        nested_calls: &[],
        builder_program_data: AccountCount::default(),
        chained: (!intent.chained.is_empty()).then_some(&intent.chained[..]),
    }
}

fn organization_account(name: &str) -> Account {
    Account { owner: REGISTRY_PROGRAM, data: organization_data(name).unwrap(), lamports: 1 }
}

/// The version account of the interface, then of the implementation.
fn versions(intent: &CompiledIntent<'_>) -> [(Address, Account); 2] {
    let account = |kind, id: &DocumentIdV1, discriminator: [u8; 8], document: &[u8]| {
        let mut data = discriminator.to_vec();
        data.resize(VERSION_DOCUMENT_OFFSET, 0);
        data.extend_from_slice(document);
        let address = intents_compiler::version_address(kind, id).unwrap();

        (address, Account { owner: REGISTRY_PROGRAM, data, lamports: 1 })
    };

    [
        account(
            DocumentKind::Interface,
            &intent.interface.document_id,
            INTERFACE_DISCRIMINATOR,
            &intent.interface.bytes,
        ),
        account(
            DocumentKind::Implementation,
            &intent.implementation.document_id,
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
    for name in ORGANIZATIONS {
        accounts.insert_fetched(&[organization_address(name).unwrap()], vec![Some(organization_account(name))]);
    }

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
