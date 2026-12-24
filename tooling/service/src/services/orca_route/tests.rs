//! The route over devnet's SOL/USDC pools `75cFnbvd…` and `5GPCnpWw…`, each read at one slot by
//! `programs/builders/orca-builder/fixtures/dump.mjs`. `programs/builders/orca-builder/tests/route.rs` swaps 1 USDC in
//! the first fixture through the builder, and pins the same output as [`USDC_FOR_SOL_IN_75CF`].

use std::num::NonZeroU64;

use crate::ErrorCode;
use axum::http::StatusCode;
use base64::Engine as _;
use serde_json::{json, Value};
use solana_rpc_client::mock_sender::MocksMap;
use solana_rpc_client_api::request::RpcRequest;

use intents_planner::json::from_base58;
use intents_planner::Account;
use intents_spec::Address;

use super::pairs::Pair;
use super::pool::{self, Pool};
use super::pricing::{ranked, Fetched, PoolWindow, Trade};
use super::{answer, listed_pools, traded_mint, SYSTEM_PROGRAM, WRAPPED_SOL};
use crate::tests::{post_json, service_with};

const DEEP: &str = include_str!("../../../../../programs/builders/orca-builder/fixtures/devnet-75cF-accounts.json");
const SHALLOW: &str = include_str!("../../../../../programs/builders/orca-builder/fixtures/devnet-5GPC-accounts.json");
const DEEP_POOL: &str = "75cFnbvdn4ZXf5SoY4JMrY2PvWgb1FrxqGLw8NtaHwpE";
const SHALLOW_POOL: &str = "5GPCnpWwoDayCP5FVCJT1cS7dePufC5FrjPTVvPoUYnm";
const DEVNET_USDC: &str = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU";
const USDC: u64 = 1_000_000;
/// The lamports that 1 USDC buys in the deep fixture.
const USDC_FOR_SOL_IN_75CF: u64 = 102_238_679;

fn address(text: &str) -> Address {
    from_base58(text).unwrap()
}

fn fixture(text: &str) -> Fetched {
    let entries: Vec<Value> = serde_json::from_str(text).unwrap();

    entries
        .iter()
        .map(|entry| {
            let account = &entry["account"];
            let data = base64::engine::general_purpose::STANDARD.decode(account["data"][0].as_str().unwrap()).unwrap();
            let owner = address(account["owner"].as_str().unwrap());
            let lamports = account["lamports"].as_u64().unwrap();

            (address(entry["pubkey"].as_str().unwrap()), Some(Account { owner, lamports, data }))
        })
        .collect()
}

fn usdc_for_sol(text: &str, pool_address: &str, amount: u64) -> Option<super::pricing::PoolQuote> {
    usdc_for_sol_at(text, pool_address, amount, 100)
}

fn usdc_for_sol_at(
    text: &str,
    pool_address: &str,
    amount: u64,
    slippage_bps: u16,
) -> Option<super::pricing::PoolQuote> {
    let fetched = fixture(text);
    let pool_address = address(pool_address);
    let pool = Pool::parse(pool_address, fetched[&pool_address].as_ref().unwrap()).unwrap();
    let unix_timestamp = pool::clock_timestamp(fetched[&pool::CLOCK_SYSVAR].as_ref().unwrap()).unwrap();
    let window = PoolWindow::of(pool, &address(DEVNET_USDC), &WRAPPED_SOL).unwrap();
    let missing: Fetched =
        window.accounts().filter(|account| !fetched.contains_key(account)).map(|account| (account, None)).collect();
    let fetched: Fetched = fetched.into_iter().chain(missing).collect();

    window.price(Trade { amount: NonZeroU64::new(amount).unwrap(), slippage_bps, unix_timestamp }, &fetched)
}

#[test]
fn the_deep_pool_wins_for_one_usdc() {
    let deep = usdc_for_sol(DEEP, DEEP_POOL, USDC).unwrap();
    let shallow = usdc_for_sol(SHALLOW, SHALLOW_POOL, USDC).unwrap();

    let quotes = ranked(vec![shallow, deep]);

    assert_eq!(quotes.first().map(|quote| quote.pool), Some(address(DEEP_POOL)));
    assert!(deep.out > shallow.out, "{deep:?} pays less than {shallow:?}");

    let answer = answer(&quotes).unwrap();
    assert_eq!(answer["outputs"], json!({ "pool": DEEP_POOL }));
    assert_eq!(answer["minOut"], deep.min_out.to_string());
    assert_eq!(answer["pools"][1]["pool"], SHALLOW_POOL);
}

#[test]
fn the_price_is_the_output_that_the_builder_pins() {
    let deep = usdc_for_sol(DEEP, DEEP_POOL, USDC).unwrap();

    assert_eq!(deep.out, USDC_FOR_SOL_IN_75CF);
    assert_eq!(deep.min_out, 101_216_292, "1% less, rounded down");
}

#[test]
fn the_quote_of_the_chosen_pool_is_the_routes_minimum() {
    let deep = usdc_for_sol(DEEP, DEEP_POOL, USDC).unwrap();
    let shallow = usdc_for_sol(SHALLOW, SHALLOW_POOL, USDC).unwrap();
    let route = answer(&ranked(vec![shallow, deep])).unwrap();

    let quote = super::quote::answer(&deep);

    assert_eq!(quote["outputs"]["minOut"], route["minOut"]);
    assert_eq!(quote, json!({ "kind": "outputs", "outputs": { "minOut": "101216292" }, "out": "102238679" }));
}

#[test]
fn the_quote_takes_the_slippage_of_the_request() {
    let quote = usdc_for_sol_at(DEEP, DEEP_POOL, USDC, 50).unwrap();

    assert_eq!(quote.out, USDC_FOR_SOL_IN_75CF);
    assert_eq!(quote.min_out, 101_727_485, "0.5% less, rounded down");
}

#[tokio::test]
async fn a_quote_of_a_slippage_past_the_amount_is_refused() {
    let service = service_with(MocksMap::default());
    let body = json!({
        "inputs": { "sell": DEVNET_USDC, "buy": "11111111111111111111111111111111", "amount": "1",
                    "pool": DEEP_POOL, "slippageBps": "10001" },
    });

    let (status, answer) = post_json(&service, "/v1/endpoints/orca/whirlpools/quote", body).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"], "`slippageBps` is not a u16 of at most 10000");
}

#[test]
fn a_swap_past_the_window_has_no_price() {
    assert_eq!(usdc_for_sol(SHALLOW, SHALLOW_POOL, u64::MAX / 2), None);
}

#[test]
fn sol_trades_as_wrapped_sol() {
    assert_eq!(traded_mint(SYSTEM_PROGRAM), WRAPPED_SOL);
    assert_eq!(bs58::encode(WRAPPED_SOL.0).into_string(), "So11111111111111111111111111111111111111112");
    assert_eq!(traded_mint(address(DEVNET_USDC)), address(DEVNET_USDC));
}

#[test]
fn no_priced_pool_is_no_route() {
    assert_eq!(answer(&[]).unwrap_err().code, ErrorCode::NoRoute);
}

#[tokio::test]
async fn a_refusal_answers_in_the_remote_form() {
    let service = service_with(MocksMap::default());
    let body = json!({
        "spec": "intents-remote@1",
        "inputs": { "sell": DEVNET_USDC, "buy": "11111111111111111111111111111111", "amount": "0" },
    });

    let (status, answer) = post_json(&service, "/v1/endpoints/orca/whirlpools/route", body).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer, json!({ "error": "`amount` is not a nonzero u64 in decimal", "code": "invalidRequest" }));
}

#[tokio::test]
async fn sell_and_buy_of_one_traded_mint_are_refused() {
    let service = service_with(MocksMap::default());
    let body = json!({
        "inputs": { "sell": "So11111111111111111111111111111111111111112", "buy": "11111111111111111111111111111111", "amount": "1" },
    });

    let (status, answer) = post_json(&service, "/v1/endpoints/orca/whirlpools/route", body).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["code"], "invalidRequest");
}

fn listing(pools: &[&str]) -> Value {
    let account = json!({
        "lamports": 1, "data": ["", "base64"], "owner": "whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc",
        "executable": false, "rentEpoch": 0, "space": 653,
    });

    pools.iter().map(|pool| json!({ "pubkey": pool, "account": account })).collect()
}

/// The mock answers the listings in turn. Whirlpool orders each pool's two mints, so one order of a
/// pair lists its pools and the other lists none.
#[tokio::test]
async fn a_listed_pair_serves_from_the_cache_and_another_pair_lists_again() {
    let answers = [listing(&[DEEP_POOL]), listing(&[]), listing(&[SHALLOW_POOL]), listing(&[])];
    let service = service_with(answers.into_iter().map(|answer| (RpcRequest::GetProgramAccounts, answer)).collect());
    let sol_usdc = Pair::of(WRAPPED_SOL, address(DEVNET_USDC)).unwrap();
    let usdc_sol = Pair::of(address(DEVNET_USDC), WRAPPED_SOL).unwrap();
    let sol_other = Pair::of(WRAPPED_SOL, Address([7; 32])).unwrap();

    assert_eq!(&*listed_pools(&service, &sol_usdc).await.unwrap(), &[address(DEEP_POOL)]);
    assert_eq!(service.chain.calls().get_program_accounts, 2);

    assert_eq!(&*listed_pools(&service, &usdc_sol).await.unwrap(), &[address(DEEP_POOL)]);
    assert_eq!(service.chain.calls().get_program_accounts, 2, "the same pair in the other order");

    assert_eq!(&*listed_pools(&service, &sol_other).await.unwrap(), &[address(SHALLOW_POOL)]);
    assert_eq!(service.chain.calls().get_program_accounts, 4);
}
