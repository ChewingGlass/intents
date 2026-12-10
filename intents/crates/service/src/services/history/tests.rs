//! Recorded devnet transactions of the bunker vault `FKcp…hZqR`: a send of 0.001 SOL that the owner
//! signed, with Kora's relay fee, and a plain transfer in. `send-accounts.json` holds each account that the text renders
//! from, as devnet held it after the send. The implementation's version account has no build byte, which the spec no
//! longer holds.
//!
//! `squads-execute.json` is a bunker's execution of a Squads proposal on a surfnet that forks mainnet. The bunker's
//! book labels USDC and the recipient. The proposal's stored check runs the transfer in the same transaction.
//! `squads-execute-accounts.json` holds each account that the transaction names, and the book.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use base64::Engine as _;
use serde_json::{json, Value};
use solana_rpc_client::mock_sender::MocksMap;
use solana_rpc_client_api::request::RpcRequest;
use tower::ServiceExt as _;

use sdp_intents_client::json::{base58, from_base58};
use sdp_intents_planner::{render_landed_call, Account, AccountMap, LandedCall, LandedCallStep, RenderedCall};
use sdp_intents_spec::Address;

use super::landed::LandedRead;
use super::render::{
    as_signed, legacy_if_signed, page_calls, Era, EraRendered, IntentCall, PageCall, SignedText, MAX_RENDER_ROUNDS,
};
use super::{failure_reason, PageQuery, MAX_PAGE};

const SEND: &str = include_str!("fixtures/send.json");
const SEND_ACCOUNTS: &str = include_str!("fixtures/send-accounts.json");
const TRANSFER_IN: &str = include_str!("fixtures/transfer-in.json");
const SQUADS_EXECUTE: &str = include_str!("fixtures/squads-execute.json");
const SQUADS_EXECUTE_ACCOUNTS: &str = include_str!("fixtures/squads-execute-accounts.json");
const SQUADS_BUNKER_VAULT: &str = "4azr3NMiKQACqSzKpQ3qiooA8fRuU5vDX9V6e7MwEFxS";
const SQUADS_VAULT: &str = "Ch8CNiBtTuyodhYxdBgT1TKPK7T4pPNbTqUrXWL415qT";
const TRANSFER_IN_SIGNATURE: &str =
    "4tPBf3x9wCtFXXDVPwjwMdzHhyqRZFT34HsWYNbLYGTtKxZTmta9ifmcWhSvTLgfQHvbi7HaTqrnDLEw2DCyW6c6";
const VAULT: &str = "FKcp37wZubqWYNNa75QJLcXxXxiZYDLwwuRYLardhZqR";
const RECIPIENT: &str = "devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE";

fn vault() -> Address {
    from_base58(VAULT).unwrap()
}

fn send() -> LandedRead {
    LandedRead::read(&serde_json::from_str(SEND).unwrap(), &vault()).unwrap()
}

/// The recorded accounts, by address. `null` is an account that did not exist.
fn recorded_accounts(fixture: &str) -> BTreeMap<String, Value> {
    serde_json::from_str(fixture).unwrap()
}

fn account(recorded: &Value) -> Option<Account> {
    let data = recorded.get("data")?.as_str()?;

    Some(Account {
        owner: from_base58(recorded.get("owner")?.as_str()?)?,
        data: base64::engine::general_purpose::STANDARD.decode(data).ok()?,
        lamports: recorded.get("lamports")?.as_u64()?,
    })
}

/// A call rendered from the recorded accounts, and the accounts that it read.
struct Recorded {
    rendered: RenderedCall,
    era: Era,
    accounts: AccountMap,
}

fn rendered(call: &LandedCall<'_>) -> RenderedCall {
    recorded(call).rendered
}

fn recorded(call: &LandedCall<'_>) -> Recorded {
    recorded_in(call, SEND_ACCOUNTS)
}

/// Renders `call` from the accounts that `fixture` records, one round at a time, as a page does. A
/// page reads the versions and the publishers in its first round, and here they take a round more.
fn recorded_in(call: &LandedCall<'_>, fixture: &str) -> Recorded {
    let recorded = recorded_accounts(fixture);
    let mut accounts = AccountMap::default();

    for _ in 0..=MAX_RENDER_ROUNDS {
        match render_landed_call(call, &accounts, &[]).unwrap() {
            LandedCallStep::Done(rendered) => {
                let EraRendered { rendered, era } = legacy_if_signed(call, *rendered, &accounts, &[]);

                return Recorded { rendered, era, accounts };
            }
            LandedCallStep::Fetch(addresses) => {
                let unrecorded: Vec<String> =
                    addresses.iter().map(base58).filter(|address| !recorded.contains_key(address)).collect();
                assert!(unrecorded.is_empty(), "record these accounts: {unrecorded:?}");

                let fetched = addresses.iter().map(|address| recorded.get(&base58(address)).and_then(account));
                accounts.insert_fetched(&addresses, fetched.collect());
            }
        }
    }

    panic!("the text needs more than {MAX_RENDER_ROUNDS} rounds")
}

fn send_call(read: &LandedRead) -> LandedCall<'_> {
    let calls: Vec<LandedCall<'_>> =
        read.calls.iter().filter_map(|call| LandedCall::parse(&call.data, &call.accounts).unwrap()).collect();
    let [call] = <[LandedCall<'_>; 1]>::try_from(calls).unwrap();

    call
}

#[test]
fn a_bunker_transaction_carries_its_intent_in_an_inner_authorization() {
    let read = send();
    let call = send_call(&read);
    let suffix = String::from_utf8_lossy(call.authorization.as_ref().unwrap().suffix).into_owned();

    assert!(suffix.contains("Network: Devnet"), "{suffix}");
    assert_eq!(read.lamports_change, Some(-1_005_000), "the send and the relay's fee");
}

#[test]
#[ignore = "the recorded devnet fixtures hold documents and intents of the spec before the reset; re-record them after the republish"]
fn renders_the_text_that_the_owner_signed() {
    let read = send();
    let call = send_call(&read);
    let rendered = rendered(&call);
    let signed = SignedText::of(&rendered.text, call.authorization.as_ref());

    assert_eq!(signed.verified, Some(true));
    assert!(signed.text.starts_with("chewing.glass/system.token.transfer@1.0.1\n\n"), "{}", signed.text);
    assert!(signed.text.contains(&format!("transfer 0.001 SOL from your vault to {RECIPIENT}")), "{}", signed.text);
    assert_eq!(rendered.display, "Send 0.001 SOL to devn…MMkE");
}

/// A text that differs from the signed one fails the owner's signature.
#[test]
#[ignore = "the recorded devnet fixtures hold documents and intents of the spec before the reset; re-record them after the republish"]
fn another_text_fails_the_signature() {
    let read = send();
    let call = send_call(&read);
    let changed = rendered(&call).text.replace("0.001 SOL", "0.002 SOL");

    assert_eq!(SignedText::of(&changed, call.authorization.as_ref()).verified, Some(false));
}

/// A text that fails the owner's signature renders again with no hinted label of today's book.
#[test]
#[ignore = "the recorded devnet fixtures hold documents and intents of the spec before the reset; re-record them after the republish"]
fn a_text_that_fails_the_signature_renders_with_no_hinted_label() {
    let read = send();
    let call = send_call(&read);
    let Recorded { rendered, era, accounts } = recorded(&call);
    let changed = RenderedCall { text: rendered.text.replace(RECIPIENT, "Dev"), ..rendered.clone() };

    let signature = |text: &str| SignedText::of(text, call.authorization.as_ref()).verified;

    assert_eq!(signature(&changed.text), Some(false));
    assert_eq!(
        as_signed(&call, EraRendered { rendered: changed.clone(), era }, &accounts, &[], signature(&changed.text)),
        rendered
    );
    assert_eq!(
        as_signed(&call, EraRendered { rendered: rendered.clone(), era }, &accounts, &[], signature(&rendered.text)),
        rendered
    );
}

fn squads_execute() -> LandedRead {
    LandedRead::read(&serde_json::from_str(SQUADS_EXECUTE).unwrap(), &from_base58(SQUADS_BUNKER_VAULT).unwrap())
        .unwrap()
}

/// The registry calls of the recorded Squads execution: the bunker's authorization, then the
/// stored check of the transfer, which holds no labels.
fn squads_execute_calls(read: &LandedRead) -> Vec<Result<IntentCall<'_>, String>> {
    let parsed = read.calls.iter().filter_map(|call| LandedCall::parse(&call.data, &call.accounts).unwrap());

    parsed.map(|call| Ok(IntentCall { call, bunker: None })).collect()
}

/// The stored check of an executed proposal prints the transfer with the labels of the bunker's
/// signed text, whose witness holds the same intent.
#[test]
#[ignore = "the recorded devnet fixtures hold documents and intents of the spec before the reset; re-record them after the republish"]
fn a_nested_intent_prints_the_labels_of_its_parents_signed_text() {
    let read = squads_execute();
    let calls = squads_execute_calls(&read);
    let page = page_calls(std::slice::from_ref(&calls));
    let [execute, transfer] = <[PageCall<'_>; 2]>::try_from(page).ok().unwrap();
    let render = |call: &LandedCall<'_>| recorded_in(call, SQUADS_EXECUTE_ACCOUNTS).rendered;

    let signed = SignedText::of(&render(&execute.call).text, execute.call.authorization.as_ref());
    let labeled = format!("transfer 1 USDC from {SQUADS_VAULT} to Bob");
    let nested = render(&transfer.call).text;
    let unlabeled = render(&calls[1].as_ref().unwrap().call).text;

    assert_eq!(signed.verified, Some(true));
    assert!(signed.text.contains(&format!("transfer 1 USDC from {SQUADS_VAULT} (\"multisig vault 0\") to Bob")));
    assert!(nested.contains(&labeled), "{nested}");
    assert!(!unlabeled.contains("USDC") && !unlabeled.contains("Bob"), "the stored check holds no labels");
}

/// When the parent's signature fails its text, the nested intent prints no hinted label either.
#[test]
#[ignore = "the recorded devnet fixtures hold documents and intents of the spec before the reset; re-record them after the republish"]
fn a_nested_intent_drops_the_labels_when_its_parents_signature_fails() {
    let read = squads_execute();
    let page = page_calls(&[squads_execute_calls(&read)]);
    let transfer = &page[1].call;
    let Recorded { rendered, era, accounts } = recorded_in(transfer, SQUADS_EXECUTE_ACCOUNTS);

    let unlabeled = as_signed(transfer, EraRendered { rendered: rendered.clone(), era }, &accounts, &[], Some(false));

    assert_eq!(
        as_signed(transfer, EraRendered { rendered: rendered.clone(), era }, &accounts, &[], Some(true)),
        rendered
    );
    assert!(!unlabeled.text.contains("Bob"), "{}", unlabeled.text);
}

#[test]
fn a_plain_transfer_in_has_no_registry_call() {
    let read = LandedRead::read(&serde_json::from_str(TRANSFER_IN).unwrap(), &vault()).unwrap();

    assert!(read.calls.is_empty());
    assert!(read.lamports_change.is_some_and(|change| change > 0));
}

#[test]
fn a_failure_reads_as_its_instruction_and_code() {
    let custom = json!({ "InstructionError": [0, { "Custom": 6001 }] });
    let named = json!({ "InstructionError": [2, "InvalidAccountData"] });

    assert_eq!(failure_reason(&custom), "instruction 1: custom error 6001");
    assert_eq!(failure_reason(&named), "instruction 3: InvalidAccountData");
    assert_eq!(failure_reason(&json!("AccountNotFound")), "AccountNotFound");
}

#[test]
fn a_page_query_takes_a_bounded_limit_and_a_signature() {
    let page = PageQuery::parse(Some(&format!("limit=5&before={TRANSFER_IN_SIGNATURE}"))).unwrap();

    assert_eq!(page.limit, 5);
    assert_eq!(page.before.map(|before| before.to_string()).as_deref(), Some(TRANSFER_IN_SIGNATURE));
    assert!(PageQuery::parse(Some(&format!("limit={}", MAX_PAGE + 1))).is_err());
    assert!(PageQuery::parse(Some("limit=0")).is_err());
    assert!(PageQuery::parse(Some("before=nope")).is_err());
    assert!(PageQuery::parse(Some("after=1")).is_err());
}

async fn history(service: &Arc<crate::Service>) -> Value {
    let uri = format!("/v1/wallets/{VAULT}/history?limit=1");
    let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let response = crate::router(Arc::clone(service)).oneshot(request).await.unwrap();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();

    serde_json::from_slice(&bytes).unwrap()
}

/// A page costs one `getSignaturesForAddress` and one `getTransaction` for each new signature. The
/// service keeps the entry, so the same page again costs no `getTransaction`.
#[tokio::test]
async fn a_kept_entry_costs_no_second_read() {
    let answer: Value = serde_json::from_str(TRANSFER_IN).unwrap();
    let page = json!([{ "signature": TRANSFER_IN_SIGNATURE, "slot": 1, "blockTime": 1_796_418_101, "err": null }]);
    let mocks: MocksMap = [
        (RpcRequest::GetSignaturesForAddress, page.clone()),
        (RpcRequest::GetTransaction, answer),
        (RpcRequest::GetSignaturesForAddress, page),
    ]
    .into_iter()
    .collect();
    let service = crate::tests::service_with(mocks);

    let first = history(&service).await;
    let second = history(&service).await;
    let calls = service.chain.calls();

    assert_eq!(first, second);
    assert_eq!(first["transactions"][0]["kind"], "other");
    assert_eq!(first["next"], TRANSFER_IN_SIGNATURE);
    assert_eq!([calls.get_signatures_for_address, calls.get_transaction], [2, 1]);
    assert_eq!([calls.get_multiple_accounts, calls.get_program_accounts], [0, 0]);
}
