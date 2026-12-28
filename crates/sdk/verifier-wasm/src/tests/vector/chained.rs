//! The review of a flow where the second intent sends what the first one receives.

use intents_spec::Index;

use super::*;

/// The wallet receives SOL. Both measured outputs name amounts that a transfer can spend.
pub(super) const PULL: &str = r#"{
  "spec": "intents@1",
  "kind": "interface",
  "id": "chewing.glass/test.pull",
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
  "id": "chewing.glass/test-pull-sol",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/test.pull@^1",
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
        "interface": "chewing.glass/test.pull@^1",
        "implementation": "chewing.glass/test-pull-sol@^1",
        "inputs": { "owner": base58(&system), "amount": "2000000000" },
    })
}

pub(super) fn pull_text(system: Address) -> String {
    format!("chewing.glass/test-pull-sol@1.0.0\n\npull 2 SOL to {}", base58(&system))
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
        text.contains("\n2. chewing.glass/system.token.transfer@1.0.3\n   transfer {step 1 received} SOL from "),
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
