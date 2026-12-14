//! `transfer-in.json` is a recorded devnet transaction that is a plain transfer of SOL into the
//! wallet `5UqY…V6qB`. It is the `getTransaction` answer, in base64 with `maxSupportedTransactionVersion` 1.
//!
//! `vector-execute.json` is the execution of an approved Squads proposal by a Vector wallet whose
//! book labels the multisig, the wallet, the multisig's vault and the recipient. The verifier ran
//! the wallet's call, and Squads ran the stored check of the transfer. `vector-execute-accounts.json`
//! holds each account that the two calls render from, as `getMultipleAccounts` answers it. The
//! `squads::history_fixture` test of the registry's integration tests writes both files. A new
//! registry layout needs a new recording, because a landed intent keeps the layout that it was sent under.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use serde_json::{json, Value};
use solana_rpc_client::mock_sender::MocksMap;
use solana_rpc_client_api::request::RpcRequest;
use tower::ServiceExt as _;

use base64::Engine as _;
use sdp_intents_check_call::vector::VectorPrograms;
use sdp_intents_client::json::{base58, from_base58};
use sdp_intents_planner::{render_landed_call, Account, AccountMap, LandedCall, LandedCallStep, RenderedCall};
use sdp_intents_registry_client::find_program_address;
use sdp_intents_spec::cluster::Cluster;
use sdp_intents_spec::Address;

use super::landed::{LandedRead, ProgramCall, RegistryCall};
use super::render::{
    as_signed, intent_json, legacy_if_signed, page_calls, Era, EraRendered, IntentCall, PageCall, SignedText,
    MAX_RENDER_ROUNDS,
};
use super::{cover, failure_reason, signed_by_wallet, Cover, PageQuery, MAX_PAGE};

const TRANSFER_IN: &str = include_str!("fixtures/transfer-in.json");
const TRANSFER_IN_SIGNATURE: &str =
    "48LypJwkkJWy8LZy3Cy4Tfcg3UYYCBBZ62yqPZf2ASYkL6QLaiavAPtQQkpYov2dreHkeKvoXbsWadqTCfQB9zHV";
const VAULT: &str = "5UqYG6WdyDzcf4NdSNNAgVh1tgNDRPy5oE61fvD1V6qB";
const VECTOR_EXECUTE: &str = include_str!("fixtures/vector-execute.json");
const VECTOR_EXECUTE_ACCOUNTS: &str = include_str!("fixtures/vector-execute-accounts.json");
/// The wallet that executed, and the multisig's vault and the recipient that its book labels.
const VOTER: &str = "4UaXVWLJcevmCuRWJNL7w9LEKmPZPWpmQvVi3MXTQTWb";
const MULTISIG_VAULT: &str = "EBKb3BcnvmEuE2LSQ7XnNPGQt36sLw4XzwtNJkMn8yAG";
const RECIPIENT: &str = "1117mWrzzrZr312ebPDHu8tbfMwFNvCvMbr6WepCNG";
/// The address that the registry's tests load the text verifier at.
const FIXTURE_VERIFIER: Address = Address([0x83; 32]);

fn vault() -> Address {
    from_base58(VAULT).unwrap()
}

fn fixture_programs() -> VectorPrograms {
    VectorPrograms { ed25519: FIXTURE_VERIFIER, ..VectorPrograms::for_cluster(Cluster::Localnet) }
}

fn vector_execute() -> LandedRead {
    LandedRead::read(&serde_json::from_str(VECTOR_EXECUTE).unwrap(), &from_base58(VOTER).unwrap()).unwrap()
}

/// The registry calls of the recording: the wallet's own, which a verifier ran, then the stored
/// check of the transfer, which Squads ran.
fn vector_calls(read: &LandedRead) -> Vec<Result<IntentCall<'_>, String>> {
    let signed = signed_by_wallet(&read.calls, &fixture_programs(), &from_base58(VOTER).unwrap());

    read.calls
        .iter()
        .zip(signed)
        .filter_map(|(registry, by_verifier)| {
            let call = LandedCall::parse(&registry.data, &registry.accounts).unwrap()?;

            Some(Ok(IntentCall { call, by_verifier }))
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
    era: Era,
    accounts: AccountMap,
}

fn recorded(call: &LandedCall<'_>) -> Recorded {
    let recorded: BTreeMap<String, Value> = serde_json::from_str(VECTOR_EXECUTE_ACCOUNTS).unwrap();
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

                let fetched = addresses.iter().map(|address| recorded.get(&base58(address)).and_then(recorded_account));
                accounts.insert_fetched(&addresses, fetched.collect());
            }
        }
    }

    panic!("the text needs more than {MAX_RENDER_ROUNDS} rounds")
}

fn execute_and_transfer<'d>(calls: &Vec<Result<IntentCall<'d>, String>>) -> [PageCall<'d>; 2] {
    <[PageCall<'d>; 2]>::try_from(page_calls(std::slice::from_ref(calls))).ok().unwrap()
}

#[test]
fn a_text_verifier_runs_the_wallets_call_and_squads_runs_the_stored_check() {
    let read = vector_execute();
    let calls = vector_calls(&read);
    let by_verifier: Vec<bool> = calls.iter().map(|call| call.as_ref().unwrap().by_verifier).collect();

    assert_eq!(by_verifier, [true, false]);
    assert!(read.calls.iter().all(|call| call.parent.is_some()), "each intent call is an inner call");
    let own = from_base58(VOTER).unwrap();
    let localnet = VectorPrograms::for_cluster(Cluster::Localnet);

    assert!(
        read.calls
            .iter()
            .filter_map(|call| call.parent.as_ref())
            .all(|parent| cover(parent, &localnet, &own) == Cover::Uncovered),
        "the registry's own verifier address is not the fixture's"
    );
}

#[test]
fn the_verifiers_check_marks_a_call_as_signed_and_a_call_without_one_is_not() {
    let read = vector_execute();
    let calls = vector_calls(&read);
    let [execute, transfer] = execute_and_transfer(&calls);
    let Recorded { rendered, accounts, .. } = recorded(&execute.call);
    let signed = |call: &LandedCall<'_>, by_verifier| {
        let rendered = Ok(recorded(call).rendered);

        intent_json(call, rendered, &accounts, by_verifier)["signed"].clone()
    };

    assert_eq!(signed(&execute.call, true), Value::Bool(true));
    assert_eq!(signed(&execute.call, false), Value::Null);
    assert_eq!(signed(&transfer.call, false), Value::Null);
    assert!(rendered.text.contains("execute tx 2 of"), "{}", rendered.text);
}

/// The verifier checked a text that the chain no longer holds, so no label of today's book is
/// known to be the signed one. The call renders with no hinted label.
#[test]
fn a_verified_call_renders_with_no_hinted_label() {
    let read = vector_execute();
    let calls = vector_calls(&read);
    let [execute, _] = execute_and_transfer(&calls);
    let Recorded { rendered, era, accounts } = recorded(&execute.call);
    let covered = SignedText::by(&rendered.text, execute.call.authorization.as_ref()).labels_covered(true);
    let render = |covered| {
        as_signed(&execute.call, EraRendered { rendered: rendered.clone(), era }, &accounts, &[], covered).unwrap()
    };

    assert_eq!(covered, Some(false));
    assert!(rendered.text.contains("\"Ops multisig\""), "{}", rendered.text);
    assert!(rendered.text.contains("\"my vault\""), "{}", rendered.text);

    let unlabeled = render(covered);

    assert!(!unlabeled.text.contains("Ops multisig") && !unlabeled.text.contains("my vault"), "{}", unlabeled.text);
    assert!(unlabeled.text.contains(VOTER), "{}", unlabeled.text);
}

/// A call that no verifier ran has no signature to check. Its labels print as before.
#[test]
fn a_call_with_no_verifier_keeps_its_labels() {
    let read = vector_execute();
    let calls = vector_calls(&read);
    let [execute, _] = execute_and_transfer(&calls);
    let Recorded { rendered, era, accounts } = recorded(&execute.call);
    let covered = SignedText::by(&rendered.text, None).labels_covered(false);

    assert_eq!(covered, None);
    assert_eq!(
        as_signed(&execute.call, EraRendered { rendered: rendered.clone(), era }, &accounts, &[], covered).unwrap(),
        rendered
    );
}

/// A call that cannot render without the labels is an error. It never prints the labeled text.
#[test]
fn a_call_that_needs_more_reads_to_drop_its_labels_is_an_error() {
    let read = vector_execute();
    let calls = vector_calls(&read);
    let [execute, _] = execute_and_transfer(&calls);
    let Recorded { rendered, era, .. } = recorded(&execute.call);

    let refused =
        as_signed(&execute.call, EraRendered { rendered, era }, &AccountMap::default(), &[], Some(false)).unwrap_err();

    assert_eq!(refused, "the text cannot render without the labels of today's book");
}

/// The stored check of an executed proposal prints the transfer with the labels of the wallet's
/// text, whose witness holds the same intent. It drops them when the wallet's labels are unproven.
#[test]
fn a_nested_intent_prints_the_labels_of_its_parents_text_only_when_they_are_proven() {
    let read = vector_execute();
    let calls = vector_calls(&read);
    let [execute, transfer] = execute_and_transfer(&calls);
    let alone = calls[1].as_ref().unwrap();
    let Recorded { rendered, era, accounts } = recorded(&transfer.call);
    let labeled = "transfer 1 SOL from treasury to Bob";
    let render = |covered| {
        as_signed(&transfer.call, EraRendered { rendered: rendered.clone(), era }, &accounts, &[], covered).unwrap()
    };

    assert!(rendered.text.contains(labeled), "{}", rendered.text);
    assert!(!recorded(&alone.call).rendered.text.contains("Bob"), "the stored check holds no labels");
    assert_eq!(render(Some(true)), rendered);
    assert_eq!(execute.call.book(), transfer.call.book());

    let unlabeled = render(Some(false));

    assert!(!unlabeled.text.contains("Bob") && !unlabeled.text.contains("treasury"), "{}", unlabeled.text);
    assert!(unlabeled.text.contains(MULTISIG_VAULT) && unlabeled.text.contains(RECIPIENT), "{}", unlabeled.text);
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

#[test]
fn later_flow_steps_carry_the_first_steps_result() {
    let step = |wallet| verifier_call(&[sdp_intents_spec::vector_flow::BEGIN_FLOW_STEP, 7], Address([wallet; 32]));

    assert_eq!(signed_flags(vec![verifier_call(&[0], Address([1; 32])), step(1), step(1)]), [true, true, true]);
    assert_eq!(signed_flags(vec![verifier_call(&[0], Address([2; 32])), step(2), step(2)]), [false, false, false]);
    assert_eq!(signed_flags(vec![step(1)]), [false], "a step with no Verify before it is not signed");
}
#[test]
fn the_wallets_system_address_names_its_vector_account() {
    let vector = Address([1; 32]);
    let system = find_program_address(&[&vector.0], &fixture_programs().core).unwrap();
    let calls = [registry_call_of(verifier_call(&[0], vector))];

    assert_eq!(signed_by_wallet(&calls, &fixture_programs(), &system), [true]);
}
