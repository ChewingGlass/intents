use super::{progress::*, *};
use crate::requests::{intents::ContinueRequest, plan::PlanRequest};
use serde_json::{json, Value};
use std::time::{Duration, UNIX_EPOCH};

use solana_rpc_client::mock_sender::MocksMap;
use solana_rpc_client_api::request::RpcRequest;

struct TestReceipt {
    signature: String,
    message: String,
    wire: String,
}

fn receipt_wire() -> TestReceipt {
    use intents_client::{json::base64, Blockhash, MessageVersion, WireMessage};
    use intents_planner::{Budget, Transaction};
    use intents_spec::Address;

    let signature = [7; 64];
    let transaction = Transaction {
        fee_payer: Address([1; 32]),
        instructions: Vec::new(),
        budget: Budget::MAXIMUM,
        priority_fee_lamports: 0,
    };
    let message = WireMessage::compile(&transaction, Blockhash::default(), MessageVersion::V1, &[]).unwrap();

    TestReceipt {
        signature: solana_signature::Signature::from(signature).to_string(),
        message: base64(message.bytes()),
        wire: base64(&message.signed(&[signature]).unwrap()),
    }
}

fn receipt_mocks(wire: Option<&str>) -> MocksMap {
    let status = json!({
        "slot": 500, "confirmations": null, "err": null, "status": { "Ok": null }, "confirmationStatus": "confirmed"
    });
    let landed = wire
        .map_or(Value::Null, |wire| json!({ "slot": 500, "meta": { "err": null }, "transaction": [wire, "base64"] }));

    [
        (RpcRequest::GetSignatureStatuses, json!({ "context": { "slot": 600 }, "value": [status] })),
        (RpcRequest::GetTransaction, landed),
        (RpcRequest::GetBlockHeight, json!(1000)),
    ]
    .into_iter()
    .collect()
}

fn attempted(signature: &str, message: &str) -> Progress {
    Progress::read(Some(&json!({
        "v": VERSION,
        "request": PlanRequest::default(),
        "pins": { "request": [] },
        "steps": { "request": {
            "attempt": { "state": "transaction", "value": {
                "step": { "transaction": { "messageBytes": message } },
                "signatures": [signature],
                "expires": { "blockHeight": 999 }
            } },
            "landed": { "signature": "forged", "slot": 0, "intents": [] },
        } },
    })))
    .unwrap()
}

#[tokio::test]
async fn a_step_lands_with_its_confirmed_transaction() {
    let TestReceipt { signature, message, wire } = receipt_wire();
    let service = crate::tests::service_with(receipt_mocks(Some(&wire)));
    let progress = attempted(&signature, &message);
    let outcomes = Outcomes::read(&service, &progress).await.unwrap();

    assert_eq!(outcomes.of("request"), Some(true));
}

#[tokio::test]
async fn another_successful_signature_cannot_advance_a_step() {
    let TestReceipt { signature, wire, .. } = receipt_wire();
    let service = crate::tests::service_with(receipt_mocks(Some(&wire)));
    let progress = attempted(&signature, "Ag==");
    let result = Outcomes::read(&service, &progress).await;

    assert!(matches!(result, Err(error) if error.code == "signatureMismatch"));
}

#[tokio::test]
async fn an_expired_attempt_with_missing_history_does_not_replan() {
    let TestReceipt { signature, message, .. } = receipt_wire();
    let service = crate::tests::service_with(receipt_mocks(None));
    let progress = attempted(&signature, &message);
    let outcomes = Outcomes::read(&service, &progress).await.unwrap();

    assert_eq!(outcomes.of("request"), None);
    assert!(matches!(in_flight(&service, &progress, "request", &outcomes).await.unwrap(), Flight::Unknown(_)));
}

#[test]
fn writes_a_utc_time() {
    assert_eq!(iso_time(UNIX_EPOCH + Duration::from_secs(1_794_686_400)), "2026-11-14T20:00:00Z");
}

#[test]
fn reads_typed_continuations_and_refuses_malformed_answers() {
    let body = |signatures: Value| {
        json!({ "progress": {
            "v": VERSION, "request": PlanRequest::default(), "pins": { "request": [] } }, "signatures": signatures })
    };

    let read = |value| serde_json::from_value::<ContinueRequest>(value);
    assert_eq!(read(body(json!(["a", "b"]))).unwrap().signatures, ["a", "b"]);
    assert!(read(body(Value::Null)).unwrap().signatures.is_empty());
    assert!(read(body(json!(["a", 1]))).is_err());
    assert!(read(body(json!("a"))).is_err());

    let mut continuation = body(json!([]));
    continuation["built"] = json!({
        "kind": "instructions",
        "instructions": [{ "programAddress": "program", "accounts": [], "data": "" }],
        "outputs": { "amount": "1" }
    });

    let built = read(continuation.clone()).unwrap().built.unwrap();
    assert!(matches!(built.answer, crate::requests::intents::BuildAnswer::Instructions { .. }));
    continuation["built"]["instructions"] = json!("invalid");
    assert!(read(continuation).is_err());
}

#[test]
fn lists_each_steps_state_and_says_when_the_last_step_ends_the_request() {
    let names = ["shield".to_owned(), "transfer".to_owned()];
    let at = |current| StepList { names: &names, current, through: current };
    let first = at(0);
    let last = at(1);

    assert_eq!(
        first.json(),
        json!([{ "name": "shield", "state": "current" }, { "name": "transfer", "state": "pending" }])
    );
    assert_eq!(first.then(), "continue");
    assert_eq!(last.then(), "done");
    assert_eq!(at(2).json()[1]["state"], "done");
}

/// One transaction packs both steps, so both are current, and the request ends when it lands.
#[test]
fn a_transaction_that_packs_the_last_step_ends_the_request() {
    let names = ["upgrade".to_owned(), "idl".to_owned()];
    let planned = PlannedStep { step: json!({ "name": "upgrade" }), expires: None, signatures: Vec::new() };
    let mut progress =
        Progress { v: VERSION, request: PlanRequest::default(), pins: Default::default(), steps: BTreeMap::new() };
    names.iter().for_each(|name| progress.step(name).attempt = Attempt::Transaction(planned.clone()));
    let packed = StepList::new(&progress, &names, 0);

    assert_eq!(
        packed.json(),
        json!([{ "name": "upgrade", "state": "current" }, { "name": "idl", "state": "current" }])
    );
    assert_eq!(packed.then(), "done");

    record_signatures(&mut progress, &names, vec!["signature".to_owned()]);
    assert!(progress.steps.values().all(|record| record.planned().unwrap().signatures == ["signature"]));

    progress.clear_planned("upgrade");
    assert!(progress.steps.values().all(|record| record.planned().is_none()));
}
