//! The review of a flow where the second intent sends what the first one receives.

use intents_spec::Index;

use super::*;

/// The wallet receives SOL. Both measured outputs name amounts that a transfer can spend.
pub(super) const PULL: &str = r#"{
  "spec": "intents@1",
  "kind": "interface",
  "id": "solana.org/test.pull",
  "version": "1.0.0",
  "inputs": [
    { "name": "owner", "type": "address", "signer": true },
    { "name": "amount", "type": "u64", "display": { "amount": { "mint": "11111111111111111111111111111111" } } }
  ],
  "outputs": [],
  "display": "{inputs.owner} pulls {inputs.amount} SOL",
  "measuredOutputs": [
    {
      "name": "received",
      "type": "u64",
      "display": { "amount": { "mint": "11111111111111111111111111111111" } }
    },
    {
      "name": "gained",
      "type": "u64",
      "display": { "amount": { "mint": "11111111111111111111111111111111" } }
    }
  ],
  "postConditions": [
    { "outflow": { "from": "{inputs.owner}", "mint": "11111111111111111111111111111111", "max": "{inputs.amount}" } }
  ]
}"#;

pub(super) const PULL_SOL: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "solana.org/test-pull-sol",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "solana.org/test.pull@^1",
  "message": "pull {inputs.amount} SOL to {inputs.owner}",
  "recipe": {
    "kind": "static",
    "accounts": [{ "name": "owner", "address": "{inputs.owner}", "writable": true, "signer": true }],
    "instructions": [
      {
        "program": "11111111111111111111111111111111",
        "accounts": ["owner", "owner"],
        "data": [
          { "value": "02000000", "encoding": "hex" },
          { "value": "{inputs.amount}", "encoding": "u64le" }
        ]
      }
    ]
  },
  "measured": {
    "received": { "delta": { "owner": "{inputs.owner}", "mint": "11111111111111111111111111111111" } },
    "gained": { "delta": { "owner": "{inputs.owner}", "mint": "11111111111111111111111111111111" } }
  }
}"#;

const REQUESTED: ChainedInputV1 = ChainedInputV1 { input: Index::new(3), step: Index::new(0), output: Index::new(0) };

pub(super) fn pull(system: Address) -> Value {
    json!({
        "interface": "solana.org/test.pull@^1",
        "implementation": "solana.org/test-pull-sol@^1",
        "inputs": { "owner": base58(&system), "amount": "2000000000" },
    })
}

pub(super) fn pull_text(system: Address) -> String {
    format!("solana.org/test-pull-sol@1.0.0\n\npull 2 SOL to {}", base58(&system))
}

pub(super) fn transfer_of_the_pull(system: Address) -> Value {
    let mut transfer = requested(system);
    transfer["inputs"]["amount"] = json!({ "from": { "intent": 0, "output": "received" } });

    transfer
}

fn flow(stated: Option<Vec<ChainedInputV1>>) -> Fixture {
    let programs = VectorPrograms::for_cluster(CLUSTER);

    Fixture::build(Flow::Chained { stated }, None, wallet_account(programs), SignatureSlot::Inline)
}

#[test]
fn a_chained_request_reviews_as_the_text_that_names_its_source() {
    let fixture = flow(None);
    let answer = fixture.review(&fixture.request);
    let text = answer["reviewed"]["text"].as_str().unwrap_or_else(|| panic!("{answer}"));

    assert_eq!(text, fixture.request["text"]);
    assert!(
        text.contains("\n2. solana.org/system.token.transfer@1.0.3\n   transfer {step 1 received} SOL from "),
        "{text}"
    );
}

#[test]
fn a_dropped_or_moved_reference_fails() {
    let stated = [
        vec![],
        vec![ChainedInputV1 { output: Index::new(1), ..REQUESTED }],
        vec![ChainedInputV1 { input: Index::new(1), ..REQUESTED }],
    ];

    for stated in stated {
        let fixture = flow(Some(stated.clone()));
        let answer = fixture.review(&fixture.request);
        let message = answer["error"]["message"].as_str().unwrap_or_else(|| panic!("{answer}"));

        assert!(message.contains("changes the requested intent's inputs"), "{stated:?}: {message}");
    }

    let same = flow(Some(vec![REQUESTED]));
    assert!(same.review(&same.request)["reviewed"].is_object());
}

/// The same bytes that state zero do not pass for a request that states an amount, or the reverse.
#[test]
fn a_reference_does_not_review_as_a_stated_amount() {
    let fixture = flow(None);
    for amount in ["0", "2000000000"] {
        let mut request = fixture.request.clone();
        request["plan"]["intents"][1]["inputs"]["amount"] = json!(amount);

        assert_eq!(fixture.review(&request)["error"]["code"], "signingReview");
    }
}

/// The review names the digest that `guard.schedule` takes for each step, from the shared function
/// that the registry calls. The second step reads the first one's output, so its digest covers the
/// first digest.
#[test]
fn each_step_has_the_digest_that_the_guard_schedules() {
    use intents_compiler::Sha256Hasher;
    use intents_spec::registry::guard_hook::{step_digest, ChainedSourceV1};

    use crate::guard_steps::interface_scope_key;

    let fixture = flow(None);
    let answer = fixture.review(&fixture.request);
    let system = fixture.system;
    let commands: Vec<Value> = [pull(system), transfer_of_the_pull(system)].iter().map(in_base_units).collect();
    let source = plan_source(&commands, Payers { fee: &FEE_PAYER, rent: &system }).to_string();
    let catalog = catalog();
    let compiled = catalog.compile_plan(&source).unwrap().intents;
    let documents = |at: usize| {
        let versions = VersionAddresses::of_documents(
            &compiled[at].interface.document_id,
            &compiled[at].implementation.document_id,
        )
        .unwrap();
        intents_spec::IntentVersions { interface: versions.interface, implementation: versions.implementation }
    };
    let first = step_digest::<Sha256Hasher>(&compiled[0].bytes, &documents(0), &[]);
    let source =
        ChainedSourceV1 { input: REQUESTED.input.into(), output: REQUESTED.output.into(), source_digest: first };
    let second = step_digest::<Sha256Hasher>(&compiled[1].bytes, &documents(1), &[source]);
    let named = |digest: [u8; 32], at: usize| {
        json!({
            "digest": base58(&Address(digest)),
            "interfaceKey": base58(&Address(interface_scope_key(&compiled[at].interface.document_id))),
        })
    };

    assert_eq!(compiled[1].chained, [REQUESTED]);
    assert_ne!(first, step_digest::<Sha256Hasher>(&compiled[1].bytes, &documents(1), &[]));
    assert_eq!(answer["reviewed"]["guardSteps"], json!([named(first, 0), named(second, 1)]), "{answer}");
}

/// A request alone, whose intents name exact versions, answers the digests that the review of its
/// prepared transaction answers. So a wallet knows the digest of a step before the service can
/// prepare it.
#[test]
fn a_request_with_exact_versions_has_the_digests_of_its_review() {
    let fixture = flow(None);
    let reviewed = fixture.review(&fixture.request);
    let system = fixture.system;
    let exact = |mut intent: Value, interface: &str, implementation: &str| {
        intent["interface"] = json!(interface);
        intent["implementation"] = json!(implementation);
        intent
    };
    let intents = [
        exact(pull(system), "solana.org/test.pull@1.0.0", "solana.org/test-pull-sol@1.0.0"),
        exact(
            transfer_of_the_pull(system),
            "solana.org/token.transfer@1.1.0",
            "solana.org/system.token.transfer@1.0.3",
        ),
    ];
    let request = json!({ "intents": intents, "feePayer": base58(&FEE_PAYER), "rentPayer": base58(&system) });
    let mut chain = fixture.chain.clone();
    let mut answer = Value::Null;
    for _ in 0..8 {
        answer = crate::guard_steps::guard_steps_json(&encoded(request.to_string().as_bytes(), &chain));
        let Some(fetch) = answer["fetch"].as_array() else { break };
        chain.extend(fetch.iter().map(|address| (from_base58(address.as_str().unwrap()).unwrap(), None)));
    }

    assert_eq!(answer["guardSteps"], reviewed["reviewed"]["guardSteps"], "{answer}");

    let mut ranged = request.clone();
    ranged["intents"][0]["interface"] = json!("solana.org/test.pull@^1");
    let refused = crate::guard_steps::guard_steps_json(&encoded(ranged.to_string().as_bytes(), &chain));
    assert_eq!(refused["error"]["code"], "guardSteps", "{refused}");
}

/// The key of an interface that a page names by its id and major version is the key that a reviewed
/// step of that interface answers.
#[test]
fn an_interface_named_by_its_major_has_the_key_of_its_steps() {
    let fixture = flow(None);
    let reviewed = fixture.review(&fixture.request);
    let input = json!({ "interface": "solana.org/token.transfer@^1" }).to_string();
    let answer = crate::guard_steps::interface_key_json(input.as_bytes());

    assert_eq!(answer["key"], reviewed["reviewed"]["guardSteps"][1]["interfaceKey"], "{answer}");
    assert_eq!(crate::guard_steps::interface_key_json(b"{}")["error"]["code"], "interfaceKey");
}

/// A schedule's stated value reads back as the intent that the request named, with the digest that
/// the review answers for its step.
#[test]
fn a_stated_action_reads_back_as_its_intent_and_digest() {
    use base64::Engine as _;
    use intents_registry_client::organization_data;

    let fixture = flow(None);
    let reviewed = fixture.review(&fixture.request);
    let system = fixture.system;
    let commands: Vec<Value> = [pull(system)].iter().map(in_base_units).collect();
    let source = plan_source(&commands, Payers { fee: &FEE_PAYER, rent: &system }).to_string();
    let catalog = catalog();
    let compiled = catalog.compile_plan(&source).unwrap().intents;
    let versions =
        VersionAddresses::of_documents(&compiled[0].interface.document_id, &compiled[0].implementation.document_id)
            .unwrap();
    let versions =
        intents_spec::IntentVersions { interface: versions.interface, implementation: versions.implementation };
    let stated = intents_spec::Versioned { versions, bytes: &compiled[0].bytes }.to_vec();
    let request = json!({ "action": base64::engine::general_purpose::STANDARD.encode(&stated) });
    let publisher = organization_address(ORGANIZATION).unwrap();
    let mut chain = fixture.chain.clone();
    chain.push((
        publisher,
        Some(Account { owner: REGISTRY_PROGRAM, lamports: 1, data: organization_data(ORGANIZATION).unwrap() }),
    ));
    let answer = crate::stated_action::stated_action_json(&encoded(request.to_string().as_bytes(), &chain));

    assert_eq!(answer["digest"], reviewed["reviewed"]["guardSteps"][0]["digest"], "{answer}");
    assert_eq!(answer["intent"]["interface"], "solana.org/test.pull@1.0.0", "{answer}");
    assert_eq!(answer["intent"]["implementation"], "solana.org/test-pull-sol@1.0.0", "{answer}");
    assert_eq!(answer["intent"]["inputs"]["amount"], "2000000000", "{answer}");
}
