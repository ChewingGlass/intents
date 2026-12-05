//! Computed reads over the quote definitions: an Orca swap in each direction, a Token-2022 mint's
//! rent, a Squads multisig's next transaction index, and the SOL value of a liquid staking token.

use serde_json::json;

use sdp_intents_compiler::Catalog;
use sdp_intents_spec::Address;

use crate::test_support::{account, chain, organization_address, SCRATCH};
use crate::{outputs_json, Account, AccountMap, PlanError, ReadRequest, ReadStep, Reader};

const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass");
const WHIRLPOOL_PROGRAM: &str = "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc";
const POOL: &str = "3KBZiL2g8C7tiJ32hTv5v3KM7aK9htpqTw4cTXz1HvPt";
const WRAPPED_SOL: &str = "So11111111111111111111111111111111111111112";
const USDC: &str = "BRjpCHtyQLNCo8gqRUr8jtdAj5AjPYQaoqbvcZiHok1k";
const SOL: &str = "11111111111111111111111111111111";
const RENT: &str = "SysvarRent111111111111111111111111111111111";
const MULTISIG: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const SQUADS: &str = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";
const MARINADE_STATE: &str = "8szGkuLTAux9XMgZ2vtY39jVSowEcpBfFfD8hXSEqdGC";
const MSOL: &str = "mSoLzYCxHdYgdzU16g5QSh3i5K3z3KZK7ytfqcJm7So";
const JITO_POOL: &str = "Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb";
const JITO_SOL: &str = "J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn";

fn definition(path: &str) -> String {
    std::fs::read_to_string(format!("{DEFINITIONS}/{path}.json")).unwrap()
}

/// The outputs of a computed read, with every account that it fetches taken from `held`.
fn read(interface: &str, implementation: &str, inputs: serde_json::Value, held: &AccountMap) -> serde_json::Value {
    let mut catalog = Catalog::default().with_publisher("chewing.glass", organization_address());
    let interface = catalog.compile_interface(&definition(interface)).unwrap();
    let interface_id = format!("{}@{}", interface.id, interface.version);
    let interface_bytes = interface.bytes.clone();
    let implementation = catalog.compile_implementation(&definition(implementation)).unwrap();
    let implementation_id = format!("{}@{}", implementation.id, implementation.version);
    let implementation_bytes = implementation.bytes.clone();
    let intent = json!({
        "spec": "sdp-intents@1.0", "kind": "intent", "interface": interface_id,
        "implementation": implementation_id, "inputs": inputs,
    });
    let intent = catalog.compile_intent(&intent.to_string()).unwrap().bytes;
    let request = ReadRequest {
        interface: &interface_bytes,
        implementation: &implementation_bytes,
        intent: &intent,
        funder: None,
    };
    let mut reader = Reader::new(request, SCRATCH).unwrap();
    let mut fetched = chain();

    let result = loop {
        match reader.next(&fetched).unwrap() {
            ReadStep::Fetch(addresses) => {
                let accounts = addresses.iter().map(|address| held.get(address).cloned()).collect();
                fetched.insert_fetched(&addresses, accounts);
            }
            ReadStep::Done(result) => break result,
            other @ (ReadStep::Simulate(_) | ReadStep::Call(_)) => panic!("a computed read only fetches: {other:?}"),
        }
    };
    let interface = sdp_intents_spec::Interface::parse(&interface_bytes).unwrap();

    serde_json::Value::Object(outputs_json(&interface, &result.outputs).unwrap())
}

fn holding(entries: &[(&str, Account)]) -> AccountMap {
    let mut held = AccountMap::default();
    let addresses: Vec<Address> = entries.iter().map(|(address, _)| account(address)).collect();
    held.insert_fetched(&addresses, entries.iter().map(|(_, held)| Some(held.clone())).collect());

    held
}

fn mint(decimals: u8) -> Account {
    let owner = account("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

    Account { owner, lamports: 1, data: [&[0u8; 44][..], &[decimals], &[0; 37]].concat() }
}

/// A Whirlpool with a fee of 0.3%, a price of 4 B for each A, wrapped SOL as A and USDC as B.
fn whirlpool() -> Account {
    let mut data = vec![0u8; 653];
    let sqrt_price: u128 = 2 << 64;
    data.splice(45..47, 3_000u16.to_le_bytes());
    data.splice(65..81, sqrt_price.to_le_bytes());
    data.splice(101..133, account(WRAPPED_SOL).0);
    data.splice(181..213, account(USDC).0);

    Account { owner: account(WHIRLPOOL_PROGRAM), lamports: 1, data }
}

fn swap(sell: &str, buy: &str) -> serde_json::Value {
    let held = holding(&[(POOL, whirlpool()), (USDC, mint(6)), (WRAPPED_SOL, mint(9)), (SOL, mint(9))]);
    let inputs = json!({ "sell": sell, "buy": buy, "amount": "1000000", "pool": POOL, "slippageBps": 100 });

    read("interfaces/token/swap/quote", "implementations/orca/whirlpools/swap/quote", inputs, &held)
}

#[test]
fn an_orca_quote_trades_at_the_pool_price_less_the_fee_and_the_slippage() {
    // 1,000,000 less 0.3% is 997,000. At 4 B for each A, A buys 3,988,000 and B buys 249,250.
    assert_eq!(swap(WRAPPED_SOL, USDC), json!({ "minOut": "3948120" }));
    assert_eq!(swap(USDC, WRAPPED_SOL), json!({ "minOut": "246757" }));
}

#[test]
fn sol_as_the_system_program_takes_its_direction_from_the_other_mint() {
    assert_eq!(swap(SOL, USDC), json!({ "minOut": "3948120" }));
    assert_eq!(swap(USDC, SOL), json!({ "minOut": "246757" }));
}

fn rent_sysvar(lamports_per_byte: u64, threshold: f64) -> Account {
    let data = [&lamports_per_byte.to_le_bytes()[..], &threshold.to_le_bytes(), &[50]].concat();

    Account { owner: account("Sysvar1111111111111111111111111111111111111"), lamports: 1, data }
}

#[test]
fn a_token_2022_quote_prices_the_mint_by_its_metadata_length() {
    let inputs = json!({ "name": "Glass", "symbol": "GLS", "uri": "https://a.example/t.json" });
    let quote = |sysvar| {
        read(
            "interfaces/token/create/quote",
            "implementations/token2022/create/quote",
            inputs.clone(),
            &holding(&[(RENT, sysvar)]),
        )
    };
    // 319 + 5 + 3 + 24 bytes, and 128 more, at 3,480 lamports a byte, twice.
    let rent = ((319 + 5 + 3 + 24 + 128) * 3_480 * 2).to_string();

    assert_eq!(quote(rent_sysvar(3_480, 2.0)), json!({ "mintRent": rent, "maxCost": rent }));
    assert_eq!(quote(rent_sysvar(6_960, 1.0)), json!({ "mintRent": rent, "maxCost": rent }));
}

#[test]
fn a_rent_sysvar_with_another_threshold_fails_the_read() {
    let mut catalog = Catalog::default().with_publisher("chewing.glass", organization_address());
    let interface = catalog.compile_interface(&definition("interfaces/token/create/quote")).unwrap().bytes.clone();
    let implementation =
        catalog.compile_implementation(&definition("implementations/token2022/create/quote")).unwrap().bytes.clone();
    let intent = json!({
        "spec": "sdp-intents@1.0", "kind": "intent", "interface": "chewing.glass/token.create.quote@1.0.0",
        "implementation": "chewing.glass/token2022.create.quote@1.0.0",
        "inputs": { "name": "a", "symbol": "b", "uri": "c" },
    });
    let intent = catalog.compile_intent(&intent.to_string()).unwrap().bytes;
    let request = ReadRequest { interface: &interface, implementation: &implementation, intent: &intent, funder: None };
    let mut reader = Reader::new(request, SCRATCH).unwrap();
    let mut fetched = chain();
    fetched.insert_fetched(&[account(RENT)], vec![Some(rent_sysvar(3_480, 1.5))]);

    assert_eq!(reader.next(&fetched).err(), Some(PlanError::Engine(sdp_intents_engine::EngineError::Compute)));
}

#[test]
fn a_squads_quote_names_the_next_transaction_index() {
    let mut data = vec![0u8; 120];
    data.splice(0..8, [224, 116, 121, 186, 68, 161, 79, 236]);
    data.splice(78..86, 41u64.to_le_bytes());
    let multisig = Account { owner: account(SQUADS), lamports: 1, data };
    let quote = read(
        "interfaces/multisig/propose/quote",
        "implementations/squads/v4/propose/quote",
        json!({ "multisig": MULTISIG }),
        &holding(&[(MULTISIG, multisig)]),
    );

    assert_eq!(quote, json!({ "transactionIndex": "42" }));
}

fn value(implementation: &str, pool: &str, held: &AccountMap) -> serde_json::Value {
    let inputs = json!({ "pool": pool, "amount": "2000000000" });

    read("interfaces/stake/liquid/value", implementation, inputs, held)
}

#[test]
fn marinade_values_msol_at_its_fixed_point_price() {
    let mut data = vec![0u8; 520];
    data.splice(8..40, account(MSOL).0);
    data.splice(512..520, (3u64 << 31).to_le_bytes());
    let state = Account { owner: account("MarBmsSgKXdrN1egZf5sqe1TMai9K1rChYNDJgjq7aD"), lamports: 1, data };
    let held = holding(&[(MARINADE_STATE, state), (MSOL, mint(9))]);

    // A price of 1.5 SOL for each mSOL.
    assert_eq!(
        value("implementations/marinade/liquid/value", MARINADE_STATE, &held),
        json!({ "lamports": "3000000000", "sol": SOL, "liquidMint": MSOL })
    );
}

#[test]
fn a_stake_pool_values_its_token_at_its_lamports_per_token() {
    let mut data = vec![0u8; 274];
    data.splice(0..1, [1]);
    data.splice(162..194, account(JITO_SOL).0);
    data.splice(258..266, 5_000u64.to_le_bytes());
    data.splice(266..274, 4_000u64.to_le_bytes());
    let pool = Account { owner: account("SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy"), lamports: 1, data };
    let held = holding(&[(JITO_POOL, pool), (JITO_SOL, mint(9))]);

    assert_eq!(
        value("implementations/splStakePool/liquid/value", JITO_POOL, &held),
        json!({ "lamports": "2500000000", "sol": SOL, "liquidMint": JITO_SOL })
    );
}
