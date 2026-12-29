use super::*;
use intents_compiler::Catalog;
use intents_planner::Estimates;
use intents_spec::Address;

#[test]
fn each_scratch_address_is_new() {
    assert_ne!(fresh_address(), fresh_address());
}

/// Prepares the mainnet USDC transfer of the fixtures against `INTENTS_RPC_URL`, a mainnet
/// RPC: two fetches, the final simulation, and the checks.
#[test]
#[ignore = "needs a mainnet RPC in INTENTS_RPC_URL"]
fn plans_an_spl_transfer_over_rpc() {
    let url = std::env::var("INTENTS_RPC_URL").unwrap();
    let mut catalog = Catalog::default()
        .with_publisher("solana.org", Address([7; 32]))
        .with_publisher("chewing.glass", Address([9; 32]))
        .compile_every_read_interface(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../definitions"
        )));
    catalog
        .compile_interface(include_str!("../../../../definitions/solana.org/compiled/interfaces/token/transfer.json"))
        .unwrap();
    catalog
        .compile_implementation(include_str!(
            "../../../../definitions/solana.org/compiled/implementations/splToken/transfer.json"
        ))
        .unwrap();
    let plan = catalog.compile_plan(include_str!("../../../../fixtures/plans/mainnet/usdc-transfer.json")).unwrap();

    let prepared = Client::new(url).prepare(&plan_request(&plan, &Estimates::default())).unwrap();

    assert_eq!(prepared.plan.intents[0].span.len(), 2);
    assert_eq!(prepared.compiled.unwrap().message.version(), MessageVersion::V1);
}
