//! `transfer-in.json` is a recorded devnet transaction that is a plain transfer of SOL into the
//! wallet `5UqY…V6qB`. It is the `getTransaction` answer, in base64 with `maxSupportedTransactionVersion` 1.
//!
//! `vector-vote.json` is the `execute` of a Vector wallet that approves a Squads proposal. The
//! wallet's book labels the multisig, the wallet, the multisig's vault and the recipient of the
//! stored transfer. The verifier checked the wallet's text, and the `Passthrough` ran the `execute`.
//! `vector-vote-accounts.json` holds each account that the call renders from, as
//! `getMultipleAccounts` answers it. `vector-squads-execute.json` and its accounts are the same
//! wallet's Squads execute of the proposal, a direct op. The `squads::history_fixture` test of the
//! registry's integration tests writes the four files. A new registry layout needs a new recording, because a landed intent keeps
//! the layout that it was sent under.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::ServiceError;
use axum::body::Body;
use axum::extract::Query;
use axum::http::Request;
use serde_json::{json, Value};
use solana_rpc_client::mock_sender::MocksMap;
use solana_rpc_client_api::request::RpcRequest;
use tower::ServiceExt as _;

use base64::Engine as _;
use intents_check_call::vector::VectorPrograms;
use intents_client::json::{base58, from_base58};
use intents_planner::{render_landed_call, Account, AccountMap, LandedCall, LandedCallStep, RenderedCall, Reviewer};
use intents_registry_client::find_program_address;
use intents_spec::chain::cluster::Cluster;
use intents_spec::Address;

use super::landed::{LandedRead, ProgramCall, RegistryCall};
use super::render::{as_signed, intent_json, labels_covered, page_calls, IntentCall, MAX_RENDER_ROUNDS};
use super::{failure_reason, landed_steps, signed_by_wallet, Page, PageQuery, MAX_PAGE};

mod chained;

const TRANSFER_IN: &str = include_str!("fixtures/transfer-in.json");
const TRANSFER_IN_SIGNATURE: &str =
    "48LypJwkkJWy8LZy3Cy4Tfcg3UYYCBBZ62yqPZf2ASYkL6QLaiavAPtQQkpYov2dreHkeKvoXbsWadqTCfQB9zHV";
const VAULT: &str = "5UqYG6WdyDzcf4NdSNNAgVh1tgNDRPy5oE61fvD1V6qB";
const VECTOR_VOTE: &str = include_str!("fixtures/vector-vote.json");
const VECTOR_VOTE_ACCOUNTS: &str = include_str!("fixtures/vector-vote-accounts.json");
const VECTOR_SQUADS_EXECUTE: &str = include_str!("fixtures/vector-squads-execute.json");
const VECTOR_SQUADS_EXECUTE_ACCOUNTS: &str = include_str!("fixtures/vector-squads-execute-accounts.json");
/// The wallet that approved, and the multisig's vault and the recipient that its book labels.
const VOTER: &str = "2ESBwPXT3iZsAGjTBzRx3vYEMqowSRms6SCk55PVV4dL";
const MULTISIG_VAULT: &str = "BqhHNiQveKPrtpnuEpHrFFhTnPbh8VcXRfwDaJoGq51N";
const RECIPIENT: &str = "1117mWrzzrZr312ebPDHu8tbfMwFNvCvMbr6WepCNG";
/// The address that the registry's tests load the text verifier at, `text_ed25519::ID`
/// (`3ugByV8AwyDqogygjeoizisxANiNqexbnws2zBzSjjUM`).
const FIXTURE_VERIFIER: Address = Address([
    43, 53, 227, 38, 19, 24, 95, 18, 177, 177, 95, 202, 145, 193, 6, 169, 58, 122, 23, 137, 219, 196, 192, 200, 196,
    125, 48, 85, 181, 227, 89, 218,
]);

fn vault() -> Address {
    from_base58(VAULT).unwrap()
}

fn fixture_programs() -> VectorPrograms {
    VectorPrograms { ed25519: FIXTURE_VERIFIER, ..VectorPrograms::for_cluster(Cluster::Localnet) }
}

fn vector_read(answer: &str) -> LandedRead {
    LandedRead::read(&serde_json::from_str(answer).unwrap(), &from_base58(VOTER).unwrap()).unwrap()
}

fn vector_vote() -> LandedRead {
    vector_read(VECTOR_VOTE)
}

/// The intent calls of a recording: the wallet's own steps, whose text a verifier checked.
fn vector_calls(read: &LandedRead) -> Vec<Result<IntentCall<'_>, String>> {
    let signed = signed_by_wallet(&read.calls, &fixture_programs(), &from_base58(VOTER).unwrap());

    read.calls
        .iter()
        .zip(signed)
        .flat_map(|(registry, by_verifier)| {
            let steps = landed_steps(registry).unwrap();

            steps.into_iter().map(move |call| Ok(IntentCall { call, by_verifier }))
        })
        .collect()
}

fn recorded_account(recorded: &Value) -> Option<Account> {
    let data = recorded.get("data")?.as_str()?;

    Some(Account {
        owner: from_base58(recorded.get("owner")?.as_str()?)?,
        data: base64::engine::general_purpose::STANDARD.decode(data).ok()?,
        lamports: recorded.get("lamports")?.as_u64()?,
    })
}

/// A call rendered from the recorded accounts, one round at a time, as a page does, and the
/// accounts that it read.
struct Recorded {
    rendered: RenderedCall,
    accounts: AccountMap,
}

/// The wallet of the recorded history, which signs the vote.
fn voter() -> [Address; 1] {
    [from_base58(VOTER).unwrap()]
}

fn recorded(call: &LandedCall<'_>) -> Recorded {
    recorded_from(call, VECTOR_VOTE_ACCOUNTS)
}

fn recorded_from(call: &LandedCall<'_>, recording: &str) -> Recorded {
    let recorded: BTreeMap<String, Value> = serde_json::from_str(recording).unwrap();
    let mut accounts = AccountMap::default();

    for _ in 0..=MAX_RENDER_ROUNDS {
        match render_landed_call(call, &accounts, &[], Reviewer::of(&voter())).unwrap() {
            LandedCallStep::Done(rendered) => return Recorded { rendered: *rendered, accounts },
            LandedCallStep::Fetch(addresses) => {
                let unrecorded: Vec<String> =
                    addresses.iter().map(base58).filter(|address| !recorded.contains_key(address)).collect();
                assert!(unrecorded.is_empty(), "record these accounts: {unrecorded:?}");

                let fetched = addresses.iter().map(|address| recorded.get(&base58(address)).and_then(recorded_account));
                accounts.insert_fetched(&addresses, fetched.collect());
            }
        }
    }

    panic!("the text needs more than {MAX_RENDER_ROUNDS} rounds")
}

fn wallet_call<'d>(calls: &Vec<Result<IntentCall<'d>, String>>) -> IntentCall<'d> {
    let [call] = <[IntentCall<'d>; 1]>::try_from(page_calls(std::slice::from_ref(calls))).ok().unwrap();

    call
}

#[test]
fn a_text_verifier_checks_the_wallets_call() {
    let read = vector_vote();
    let calls = vector_calls(&read);
    let by_verifier: Vec<bool> = calls.iter().map(|call| call.as_ref().unwrap().by_verifier).collect();

    assert_eq!(by_verifier, [true]);
    assert!(read.calls.iter().all(|call| call.parent.is_some()), "each registry call is an inner call");
}

#[test]
fn the_verifiers_check_marks_a_call_as_signed_and_a_call_without_one_is_not() {
    let read = vector_vote();
    let calls = vector_calls(&read);
    let approve = wallet_call(&calls);
    let Recorded { rendered, accounts } = recorded(&approve.call);
    let signed = |call: &LandedCall<'_>, by_verifier| {
        let rendered = Ok(recorded(call).rendered);

        intent_json(call, rendered, &accounts, by_verifier)["signed"].clone()
    };

    assert_eq!(signed(&approve.call, true), Value::Bool(true));
    assert_eq!(signed(&approve.call, false), Value::Null);
    assert!(rendered.part.text().contains("approve tx 2 of"), "{}", rendered.part.text());
}

/// The verifier checked a text that the chain no longer holds, so no label of today's book is
/// known to be the signed one. The call renders with no label of the book. The principal prints
/// as its own label, which comes from no book.
#[test]
fn a_verified_call_renders_with_no_label_of_the_book() {
    let read = vector_vote();
    let calls = vector_calls(&read);
    let approve = wallet_call(&calls);
    let Recorded { rendered, accounts } = recorded(&approve.call);
    let covered = labels_covered(true);
    let render =
        |covered| as_signed(&approve.call, rendered.clone(), &accounts, &[], covered, Reviewer::of(&voter())).unwrap();

    assert_eq!(covered, Some(false));
    assert!(rendered.part.text().contains("\"Ops multisig\""), "{}", rendered.part.text());
    assert!(rendered.part.text().contains("\"my vault\""), "{}", rendered.part.text());

    let unlabeled = render(covered);

    assert!(!unlabeled.part.text().contains("Ops multisig"), "{}", unlabeled.part.text());
    assert!(unlabeled.part.text().contains("as \"my vault\""), "{}", unlabeled.part.text());
    assert!(!unlabeled.part.text().contains(VOTER), "{}", unlabeled.part.text());
}

/// The history of another wallet renders the vote with no own label, because that wallet does not
/// hold the vote's principal. The call renders without its book, whose label of the voter is
/// `my vault` too.
#[test]
fn another_wallets_history_prints_no_own_label() {
    let read = vector_vote();
    let calls = vector_calls(&read);
    let approve = wallet_call(&calls);
    let Recorded { accounts, .. } = recorded(&approve.call);
    let other = [Address([9; 32])];
    let LandedCallStep::Done(rendered) =
        render_landed_call(&approve.call.without_book(), &accounts, &[], Reviewer::of(&other)).unwrap()
    else {
        panic!("the recorded accounts render the vote")
    };
    let text = rendered.part.text();

    assert!(!text.contains("my vault") && text.contains(VOTER), "{text}");
}

/// A call that no verifier ran has no signature to check. Its labels print as before.
#[test]
fn a_call_with_no_verifier_keeps_its_labels() {
    let read = vector_vote();
    let calls = vector_calls(&read);
    let approve = wallet_call(&calls);
    let Recorded { rendered, accounts } = recorded(&approve.call);
    let covered = labels_covered(false);

    assert_eq!(covered, None);
    assert_eq!(
        as_signed(&approve.call, rendered.clone(), &accounts, &[], covered, Reviewer::of(&voter())).unwrap(),
        rendered
    );
}

/// A call that cannot render without the labels is an error. It never prints the labeled text.
#[test]
fn a_call_that_needs_more_reads_to_drop_its_labels_is_an_error() {
    let read = vector_vote();
    let calls = vector_calls(&read);
    let approve = wallet_call(&calls);
    let Recorded { rendered, .. } = recorded(&approve.call);

    let refused = as_signed(&approve.call, rendered, &AccountMap::default(), &[], Some(false), Reviewer::of(&voter()))
        .unwrap_err();

    assert_eq!(refused, "the text cannot render without the labels of today's book");
}

/// The vote prints the intent of the stored `execute`, a transfer, with the labels of the wallet's book. It
/// drops them when the wallet's labels are unproven.
#[test]
fn a_nested_intent_prints_the_labels_of_its_parents_text_only_when_they_are_proven() {
    let read = vector_vote();
    let calls = vector_calls(&read);
    let approve = wallet_call(&calls);
    let Recorded { rendered, accounts } = recorded(&approve.call);
    let labeled = "transfer 1 SOL from treasury to Bob";
    let render =
        |covered| as_signed(&approve.call, rendered.clone(), &accounts, &[], covered, Reviewer::of(&voter())).unwrap();

    assert!(rendered.part.text().contains(labeled), "{}", rendered.part.text());
    assert_eq!(render(Some(true)), rendered);

    let unlabeled = render(Some(false));

    assert!(
        !unlabeled.part.text().contains("Bob") && !unlabeled.part.text().contains("treasury"),
        "{}",
        unlabeled.part.text()
    );
    assert!(
        unlabeled.part.text().contains(MULTISIG_VAULT) && unlabeled.part.text().contains(RECIPIENT),
        "{}",
        unlabeled.part.text()
    );
}

/// The step of a direct op is in the `check_direct_v1` of its `Verify`, and its text names the
/// transaction and not the stored transfer. The stored `execute` that Squads runs is a call of its
/// own, which the wallet did not sign.
#[test]
fn a_direct_op_renders_from_the_check_of_its_verify() {
    let read = vector_read(VECTOR_SQUADS_EXECUTE);
    let calls = vector_calls(&read);
    let by_verifier: Vec<bool> = calls.iter().map(|call| call.as_ref().unwrap().by_verifier).collect();
    let [execute, stored] = page_calls(std::slice::from_ref(&calls)).try_into().ok().unwrap();
    let text = |call: &IntentCall<'_>| recorded_from(&call.call, VECTOR_SQUADS_EXECUTE_ACCOUNTS).rendered.part.text();

    assert_eq!(by_verifier, [true, false]);
    assert!(text(&execute).contains("execute tx 2 of \"Ops multisig\" as \"my vault\"\n"), "{}", text(&execute));
    assert!(text(&stored).starts_with("solana.org/system.token.transfer@"), "{}", text(&stored));
}

/// The history of another wallet renders the direct op with no own label. The call renders without
/// its book, whose label of the voter is `my vault` too.
#[test]
fn another_wallets_history_prints_no_own_label_in_a_direct_op() {
    let read = vector_read(VECTOR_SQUADS_EXECUTE);
    let calls = vector_calls(&read);
    let [execute, _] = page_calls(std::slice::from_ref(&calls)).try_into().ok().unwrap();
    let accounts = recorded_from(&execute.call, VECTOR_SQUADS_EXECUTE_ACCOUNTS).accounts;
    let render = |reviewer: &[Address]| {
        let rendered = render_landed_call(&execute.call.without_book(), &accounts, &[], Reviewer::of(reviewer));
        let LandedCallStep::Done(rendered) = rendered.unwrap() else { panic!("the recorded accounts render the op") };

        rendered.part.text()
    };

    assert!(render(&voter()).contains("as \"my vault\"\n"), "{}", render(&voter()));
    let other = render(&[Address([9; 32])]);
    assert!(!other.contains("my vault") && other.contains(VOTER), "{other}");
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
    let parse = |query: &str| {
        let uri: axum::http::Uri = format!("/history?{query}").parse().unwrap();
        let Query(query) = Query::<PageQuery>::try_from_uri(&uri).map_err(ServiceError::from)?;

        Page::try_from(query)
    };
    let page = parse(&format!("limit=5&before={TRANSFER_IN_SIGNATURE}&lists=a.com%2Fx,b.com%2Fy")).unwrap();

    assert_eq!(page.limit, 5);
    assert_eq!(page.before.map(|before| before.to_string()).as_deref(), Some(TRANSFER_IN_SIGNATURE));
    assert_eq!(page.lists, ["a.com/x", "b.com/y"]);
    assert!(parse(&format!("limit={}", MAX_PAGE + 1)).is_err());
    assert!(parse("limit=0").is_err());
    assert!(parse("before=nope").is_err());
    assert!(parse("after=1").is_err());
    assert!(parse("limit=1&limit=2").is_err());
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

fn verifier_call(data: &[u8], wallet: Address) -> ProgramCall {
    ProgramCall { program: FIXTURE_VERIFIER, data: data.to_vec(), accounts: vec![wallet] }
}

fn registry_call_of(parent: ProgramCall) -> RegistryCall {
    RegistryCall { data: Vec::new(), accounts: Vec::new(), parent: Some(parent) }
}

fn signed_flags(parents: Vec<ProgramCall>) -> Vec<bool> {
    let calls: Vec<RegistryCall> = parents.into_iter().map(registry_call_of).collect();

    signed_by_wallet(&calls, &fixture_programs(), &Address([1; 32]))
}

#[test]
fn another_wallets_text_does_not_sign_this_wallets_call() {
    assert_eq!(signed_flags(vec![verifier_call(&[0, 7], Address([2; 32]))]), [false]);
}

#[test]
fn the_wallets_own_text_signs_its_call() {
    assert_eq!(signed_flags(vec![verifier_call(&[0, 7], Address([1; 32]))]), [true]);
}

/// The `execute` of a `Passthrough` takes the result of the `Verify` before it, whose check
/// rendered its text.
#[test]
fn a_passthrough_execute_carries_the_result_of_its_verify() {
    let passthrough = ProgramCall { program: fixture_programs().core, data: vec![1], accounts: Vec::new() };

    let own = signed_flags(vec![verifier_call(&[0], Address([1; 32])), passthrough.clone()]);
    assert_eq!(own, [true, true]);
    let other = signed_flags(vec![verifier_call(&[0], Address([2; 32])), passthrough.clone()]);
    assert_eq!(other, [false, false]);
    assert_eq!(signed_flags(vec![passthrough]), [false], "a Passthrough with no Verify before it is not signed");
}

#[test]
fn the_wallets_system_address_names_its_vector_account() {
    let vector = Address([1; 32]);
    let system = find_program_address(&[&vector.0], &fixture_programs().core).unwrap();
    let calls = [registry_call_of(verifier_call(&[0], vector))];

    assert_eq!(signed_by_wallet(&calls, &fixture_programs(), &system), [true]);
}
