//! Computed reads over the quote definitions: an Orca swap in each direction, a Kamino Lend
//! deposit, a Token-2022 mint's rent, a Squads multisig's next transaction index, and the SOL value
//! of a liquid staking token. An `ensure` refuses a pair or an asset that the account does not hold.

use serde_json::json;

use sdp_intents_compiler::Catalog;
use sdp_intents_engine::EngineError;
use sdp_intents_spec::Address;

use crate::test_support::{account, chain, organization_address, SCRATCH};
use crate::{outputs_json, Account, AccountMap, PlanError, ReadRequest, ReadStep, Reader};

const DEFINITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/chewing.glass");
/// The 1.x swap documents, which stay published beside the 2.0.0 ones in `DEFINITIONS`.
const SWAP_1X: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/definitions/swap-1.x");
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
const KAMINO_RESERVE: &str = "HRwMj8uuoGVWCanKzKvpTWN5ZvXjtjKGxcFbn2qTPKMW";

fn definition(path: &str) -> String {
    std::fs::read_to_string(format!("{DEFINITIONS}/{path}.json")).unwrap()
}

fn swap_1x(path: &str) -> String {
    std::fs::read_to_string(format!("{SWAP_1X}/{path}.json")).unwrap()
}

/// The outputs of a computed read, with every account that it fetches taken from `held`.
fn read(interface: &str, implementation: &str, inputs: serde_json::Value, held: &AccountMap) -> serde_json::Value {
    attempt(&definition(interface), &definition(implementation), inputs, held).unwrap()
}

/// The outputs of a computed read from the definitions' text, or the error that ends it.
fn attempt(
    interface: &str,
    implementation: &str,
    inputs: serde_json::Value,
    held: &AccountMap,
) -> Result<serde_json::Value, PlanError> {
    let mut catalog = Catalog::default().with_publisher("chewing.glass", organization_address());
    let interface = catalog.compile_interface(interface).unwrap();
    let interface_id = format!("{}@{}", interface.id, interface.version);
    let interface_bytes = interface.bytes.clone();
    let implementation = catalog.compile_implementation(implementation).unwrap();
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
        match reader.next(&fetched)? {
            ReadStep::Fetch(addresses) => {
                let accounts = addresses.iter().map(|address| held.get(address).cloned()).collect();
                fetched.insert_fetched(&addresses, accounts);
            }
            ReadStep::Done(result) => break result,
            other @ (ReadStep::Simulate(_) | ReadStep::Call(_)) => panic!("a computed read only fetches: {other:?}"),
        }
    };
    let interface = sdp_intents_spec::Interface::parse(&interface_bytes).unwrap();

    Ok(serde_json::Value::Object(outputs_json(&interface, &result.outputs).unwrap()))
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

fn swap_held() -> AccountMap {
    holding(&[(POOL, whirlpool()), (USDC, mint(6)), (WRAPPED_SOL, mint(9)), (SOL, mint(9)), (JITO_SOL, mint(9))])
}

fn try_swap(sell: &str, buy: &str) -> Result<serde_json::Value, PlanError> {
    let inputs = json!({ "sell": sell, "buy": buy, "amount": "1000000", "pool": POOL, "slippageBps": 100 });
    let interface = swap_1x("interfaces/token/swap/quote");

    attempt(&interface, &swap_1x("implementations/orca/whirlpools/swap/quote"), inputs, &swap_held())
}

fn swap(sell: &str, buy: &str) -> serde_json::Value {
    try_swap(sell, buy).unwrap()
}

/// The quote of `token.swap.quote` 2.0.0, whose `pool` is an input of the Orca quote.
fn try_swap_2(sell: &str, buy: &str) -> Result<serde_json::Value, PlanError> {
    let inputs = json!({ "sell": sell, "buy": buy, "amount": "1000000", "pool": POOL, "slippageBps": 100 });
    let interface = definition("interfaces/token/swap/quote");

    attempt(&interface, &definition("implementations/orca/whirlpools/swap/quote"), inputs, &swap_held())
}

fn ensure_failed(result: Result<serde_json::Value, PlanError>) -> bool {
    matches!(result, Err(PlanError::Engine(EngineError::EnsureFailed { .. })))
}

#[test]
fn an_orca_quote_trades_at_the_pool_price_less_the_fee_and_the_slippage() {
    // 1,000,000 less 0.3% is 997,000. At 4 B for each A, A buys 3,988,000 and B buys 249,250.
    assert_eq!(swap(WRAPPED_SOL, USDC), json!({ "minOut": "3948120" }));
    assert_eq!(swap(USDC, WRAPPED_SOL), json!({ "minOut": "246757" }));
}

#[test]
fn the_orca_quote_of_version_2_prices_its_own_pool_as_version_1_does() {
    for (sell, buy) in [(WRAPPED_SOL, USDC), (USDC, WRAPPED_SOL), (SOL, USDC), (USDC, SOL)] {
        assert_eq!(try_swap_2(sell, buy).unwrap(), swap(sell, buy), "{sell} for {buy}");
    }

    assert!(ensure_failed(try_swap_2(SOL, JITO_SOL)));
}

#[test]
fn sol_as_the_system_program_takes_its_direction_from_the_other_mint() {
    assert_eq!(swap(SOL, USDC), json!({ "minOut": "3948120" }));
    assert_eq!(swap(USDC, SOL), json!({ "minOut": "246757" }));
}

#[test]
fn an_orca_quote_refuses_a_pair_that_the_pool_does_not_trade() {
    assert!(ensure_failed(try_swap(SOL, JITO_SOL)));
    assert!(ensure_failed(try_swap(JITO_SOL, USDC)));
    assert!(ensure_failed(try_swap(USDC, JITO_SOL)));
    assert!(ensure_failed(try_swap(USDC, USDC)));
    assert!(ensure_failed(try_swap(SOL, WRAPPED_SOL)));
}

/// A Kamino Lend reserve that lends `lent` and holds 1,000 tokens for 800 shares.
fn reserve(lent: &str) -> Account {
    let mut data = vec![0u8; 2600];
    data.splice(0..8, [0x2b, 0xf2, 0xcc, 0xca, 0x1a, 0xf7, 0x3b, 0x7f]);
    data.splice(128..160, account(lent).0);
    data.splice(224..232, 1_000_000_000u64.to_le_bytes());
    data.splice(2592..2600, 800_000_000u64.to_le_bytes());

    Account { owner: account("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"), lamports: 1, data }
}

fn deposit(lent: &str, asset: &str) -> Result<serde_json::Value, PlanError> {
    let held = holding(&[(KAMINO_RESERVE, reserve(lent)), (USDC, mint(6)), (JITO_SOL, mint(9)), (SOL, mint(9))]);
    let inputs = json!({ "vault": KAMINO_RESERVE, "asset": asset, "amount": "1000000", "slippageBps": 100 });
    let interface = definition("interfaces/vault/deposit/quote");

    attempt(&interface, &definition("implementations/kamino/lend/vault/deposit/quote"), inputs, &held)
}

#[test]
fn a_kamino_quote_refuses_an_asset_that_the_reserve_does_not_lend() {
    // 1 USDC buys 0.8 shares, less 1% slippage.
    assert_eq!(deposit(USDC, USDC).unwrap(), json!({ "minShares": "792000" }));
    assert_eq!(deposit(WRAPPED_SOL, SOL).unwrap(), json!({ "minShares": "792000" }));
    assert!(ensure_failed(deposit(USDC, JITO_SOL)));
    assert!(ensure_failed(deposit(USDC, SOL)));
}

/// A read of `token.swap.quote` whose `minOut` is `expression`, with every input from the test.
fn computed(expression: serde_json::Value, slippage_bps: u16) -> Result<serde_json::Value, PlanError> {
    let implementation = json!({
        "spec": "sdp-intents@1.12", "kind": "implementation", "id": "chewing.glass/test.ensure.quote",
        "version": "1.0.0", "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
        "implements": "chewing.glass/token.swap.quote@^1",
        "message": "quote {outputs.minOut} of {inputs.buy} for {inputs.amount} of {inputs.sell} less {inputs.slippageBps} bps",
        "recipe": { "kind": "read", "accounts": [], "outputs": { "minOut": expression } },
    });
    let inputs = json!({ "sell": USDC, "buy": WRAPPED_SOL, "amount": "1000", "slippageBps": slippage_bps });
    let held = holding(&[(USDC, mint(6)), (WRAPPED_SOL, mint(9))]);

    attempt(&swap_1x("interfaces/token/swap/quote"), &implementation.to_string(), inputs, &held)
}

/// Whether the slippage is 100 bps and the amount is not zero.
fn condition() -> serde_json::Value {
    json!({ "and": [{ "equals": ["{inputs.slippageBps}", "100"] }, { "or": ["0", "{inputs.amount}"] }] })
}

#[test]
fn an_ensure_gives_its_value_when_its_condition_holds() {
    let ensured = json!({ "ensure": [condition(), "{inputs.amount}"] });

    assert_eq!(computed(ensured, 100).unwrap(), json!({ "minOut": "1000" }));
}

#[test]
fn an_ensure_fails_the_read_when_its_condition_is_zero() {
    let ensured = json!({ "ensure": [condition(), "{inputs.amount}"] });

    assert!(ensure_failed(computed(ensured, 50)));
}

#[test]
fn an_ensure_inside_a_mul_div_fails_the_output() {
    let nested = json!({ "mulDiv": [
        { "ensure": [condition(), "{inputs.amount}"] },
        { "sub": ["10000", "{inputs.slippageBps}"] },
        "10000",
    ] });

    assert_eq!(computed(nested.clone(), 100).unwrap(), json!({ "minOut": "990" }));
    assert!(ensure_failed(computed(nested, 50)));
}

#[test]
fn a_select_does_not_fail_on_an_ensure_that_it_does_not_take() {
    let untaken = json!({ "select": [
        { "equals": ["{inputs.slippageBps}", "50"] },
        "{inputs.amount}",
        { "ensure": [condition(), "{inputs.amount}"] },
    ] });

    assert_eq!(computed(untaken, 50).unwrap(), json!({ "minOut": "1000" }));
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
        "implementation": "chewing.glass/token2022.create.quote@1.0.1",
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
