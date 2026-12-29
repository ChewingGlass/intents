use serde_json::{json, Value};

use super::ux_findings;
use crate::diagnostic::Code;

fn swap() -> Value {
    json!({
        "kind": "interface",
        "id": "acme/token.swap",
        "version": "1.0.0",
        "index": { "approvals": { "acme/pool.swap": ["1.0.0"] } },
        "reads": [{ "name": "quote", "interface": "acme/token.swap.quote@^1", "inputs": { "amount": "{inputs.amount}" } }],
        "inputs": [
            { "name": "owner", "type": "address", "signer": true },
            { "name": "sell", "type": "mint" },
            { "name": "buy", "type": "mint" },
            { "name": "amount", "type": "u64", "display": { "amount": { "mint": "{inputs.sell}" } } },
            { "name": "minOut", "type": "u64", "display": { "amount": { "mint": "{inputs.buy}" } },
              "from": "{reads.quote.outputs.minOut}", "rank": "higher" },
            { "name": "pool", "type": "address", "optional": true }
        ],
        "outputs": [],
        "display": "Swap {inputs.amount} {inputs.sell} for {inputs.buy}, receiving at least {inputs.minOut}",
        "examples": [{
            "inputs": { "amount": "1", "sell": "SOL", "buy": "USDC", "minOut": "9.5" },
            "sentence": "Swap 1 SOL for USDC, receiving at least 9.5"
        }]
    })
}

fn quote() -> Value {
    json!({
        "kind": "interface",
        "id": "acme/token.swap.quote",
        "version": "1.0.0",
        "read": true,
        "inputs": [{ "name": "amount", "type": "u64" }, { "name": "slippageBps", "type": "u16", "default": "100" }],
        "outputs": [{ "name": "minOut", "type": "u64" }, { "name": "liquidMint", "type": "mint" }],
        "display": "Quote a swap of {inputs.amount}"
    })
}

fn implementation() -> Value {
    json!({
        "kind": "implementation",
        "id": "acme/pool.swap",
        "version": "1.0.0",
        "implements": "acme/token.swap@^1",
        "applies": [{ "value": "{inputs.pool}", "present": true, "message": "name the pool to swap in" }],
        "message": "swap {inputs.amount} of {inputs.sell} for at least {inputs.minOut} of {inputs.buy}"
    })
}

fn set(mut value: Value, pointer: &str, to: Value) -> Value {
    *value.pointer_mut(pointer).unwrap() = to;
    value
}

fn without(mut value: Value, pointer: &str, key: &str) -> Value {
    value.pointer_mut(pointer).unwrap().as_object_mut().unwrap().remove(key);
    value
}

fn with(mut value: Value, key: &str, to: Value) -> Value {
    value.as_object_mut().unwrap().insert(key.to_owned(), to);
    value
}

/// The codes of the first document's findings, among `others`.
fn codes(document: Value, others: &[Value]) -> Vec<Code> {
    let texts: Vec<String> = [document].iter().chain(others).map(Value::to_string).collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();

    ux_findings(&texts).first().unwrap().iter().map(|finding| finding.code).collect()
}

#[test]
fn the_good_documents_have_no_findings() {
    assert_eq!(codes(swap(), &[quote()]), []);
    assert_eq!(codes(quote(), &[swap()]), []);
    assert_eq!(codes(implementation(), &[swap(), quote()]), []);
}

#[test]
fn every_applies_check_has_a_message() {
    let silent = without(implementation(), "/applies/0", "message");

    assert_eq!(codes(silent, &[swap(), quote()]), [Code::AppliesWithoutMessage]);
}

#[test]
fn a_text_holds_no_raw_address_input_key_or_doubled_punctuation() {
    let texts = [
        "send {inputs.amount} to 9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM",
        "swap {inputs.amount}, keeping minOut",
        "swap {inputs.amount}.. then stop",
        "swap {inputs.amount} , . then stop",
    ];

    for text in texts {
        let message = set(implementation(), "/message", json!(text));
        assert_eq!(codes(message, &[swap(), quote()]), [Code::RawText], "{text}");
    }

    let check =
        set(implementation(), "/applies/0/message", json!("the pool must not be 11111111111111111111111111111111"));
    assert_eq!(codes(check, &[swap(), quote()]), [Code::RawText]);

    let display =
        set(swap(), "/display", json!("Swap {inputs.amount} {inputs.sell} for {inputs.buy}, at least minOut"));
    assert!(codes(display, &[quote()]).contains(&Code::RawText));
}

#[test]
fn an_amount_takes_a_unit_that_the_wallet_knows_before_it_plans() {
    let output_unit = |output: &str| {
        let interface = set(swap(), "/inputs/4/display/amount/mint", json!(format!("{{outputs.{output}}}")));
        set(interface, "/outputs", json!([{ "name": output, "type": "mint" }]))
    };

    assert_eq!(codes(output_unit("sol"), &[quote()]), [Code::UnresolvedUnit]);
    assert_eq!(codes(output_unit("liquidMint"), &[quote()]), []);

    let literal = set(swap(), "/inputs/4/display/amount/mint", json!("11111111111111111111111111111111"));
    assert_eq!(codes(literal, &[quote()]), []);
}

#[test]
fn a_quoted_bound_has_a_unit_and_a_rank() {
    let unranked = without(swap(), "/inputs/4", "rank");
    assert_eq!(codes(unranked.clone(), &[quote()]), [Code::UnrankedBound]);

    let stated = with(unranked.clone(), "unranked", json!("one implementation serves every pool"));

    assert_eq!(codes(stated, &[quote()]), []);

    let both = with(swap(), "unranked", json!("one implementation serves every pool"));
    assert_eq!(codes(both, &[quote()]), [Code::UnrankedBound]);

    let empty = with(unranked, "unranked", json!(" "));
    assert_eq!(codes(empty, &[quote()]), [Code::UnrankedBound]);

    let unitless = without(swap(), "/inputs/4", "display");
    let unitless = set(unitless, "/display", json!("Swap {inputs.amount} {inputs.sell} for {inputs.buy}"));
    let unitless = set(unitless, "/examples/0/sentence", json!("Swap 1 SOL for USDC"));
    assert_eq!(codes(unitless, &[quote()]), [Code::UnresolvedUnit]);
}

#[test]
fn a_bound_without_a_unit_states_why() {
    let unitless = without(swap(), "/inputs/4", "display");
    let unitless = set(unitless, "/display", json!("Swap {inputs.amount} {inputs.sell} for {inputs.buy}"));
    let unitless = set(unitless, "/examples/0/sentence", json!("Swap 1 SOL for USDC"));
    let reason = |reasons: Value| with(unitless.clone(), "baseUnits", reasons);

    assert_eq!(codes(reason(json!({ "minOut": "the protocol fixes the decimals" })), &[quote()]), []);
    assert_eq!(codes(reason(json!({ "minOut": " " })), &[quote()]), [Code::UnresolvedUnit]);
    assert_eq!(codes(reason(json!("the protocol fixes the decimals")), &[quote()]), [Code::UnresolvedUnit; 2]);
    assert_eq!(codes(reason(json!({ "amount": "a stated amount" })), &[quote()]), [Code::UnresolvedUnit; 2]);

    let with_unit = with(swap(), "baseUnits", json!({ "minOut": "the protocol fixes the decimals" }));
    assert_eq!(codes(with_unit, &[quote()]), [Code::UnresolvedUnit]);
}

#[test]
fn two_actions_do_not_read_one_command() {
    let claim = |id: &str, display: &str| {
        json!({
            "kind": "interface",
            "id": id,
            "version": "1.0.0",
            "index": { "approvals": { "acme/x": ["1.0.0"] } },
            "inputs": [{ "name": "owner", "type": "address", "signer": true }, { "name": "mint", "type": "mint" }],
            "outputs": [],
            "display": display,
            "examples": [{ "inputs": { "mint": "ORE" }, "sentence": display.replace("{inputs.mint}", "ORE") }]
        })
    };
    let mining = claim("acme/miner.claim", "Claim {inputs.mint} of mining rewards");
    let staking = claim("acme/stake.claim", "Claim {inputs.mint} of staking yield");

    assert_eq!(codes(mining.clone(), &[staking]), [Code::AmbiguousVerb]);

    let apart = claim("acme/stake.claim", "Claim staking yield in {inputs.mint}");
    assert_eq!(codes(mining.clone(), &[apart]), []);

    let elsewhere = claim("other/stake.claim", "Claim {inputs.mint} of staking yield");
    assert_eq!(codes(mining.clone(), &[elsewhere]), [Code::AmbiguousVerb]);

    let mut more = claim("acme/stake.claim", "Claim {inputs.mint} for {inputs.to}");
    more["inputs"].as_array_mut().unwrap().push(json!({ "name": "to", "type": "address" }));
    assert_eq!(codes(mining, &[more]), []);
}

/// The wallet fills its own scope, so the words before "in scope" are the tail of the command.
#[test]
fn a_tail_tells_two_commands_apart() {
    let story = |id: &str, display: &str| {
        json!({
            "kind": "interface",
            "id": id,
            "version": "1.0.0",
            "index": { "approvals": { "acme/x": ["1.0.0"] } },
            "inputs": [
                { "name": "authority", "type": "address", "signer": true },
                { "name": "scope", "type": "address" },
                { "name": "actions", "type": { "array": "string" } }
            ],
            "outputs": [],
            "display": display,
            "examples": [{
                "inputs": { "scope": "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM", "actions": ["sends"] },
                "sentence": display.replace("{inputs.actions}", "sends").replace("{inputs.scope}", "9WzD…AWWM")
            }]
        })
    };
    let only = story("acme/scope.only", "Only allow {inputs.actions} in scope {inputs.scope}");
    let labeled =
        story("acme/scope.labeled", "Only allow {inputs.actions} to labeled addresses in scope {inputs.scope}");
    let blocked = story("acme/scope.blocked", "Only allow {inputs.actions} to no one in scope {inputs.scope}");

    assert_eq!(codes(only.clone(), std::slice::from_ref(&labeled)), []);
    assert_eq!(codes(labeled, &[blocked]), []);

    let same = story("acme/scope.same", "Only allow {inputs.actions} for scope {inputs.scope}");
    assert_eq!(codes(only, &[same]), [Code::AmbiguousVerb]);
}

#[test]
fn a_filler_word_does_not_start_an_option() {
    let interface = set(swap(), "/inputs/5/name", json!("forPool"));

    assert_eq!(codes(interface, &[quote()]), [Code::FillerCollision]);
}

#[test]
fn an_action_has_examples_that_render_its_sentence() {
    assert_eq!(codes(without(swap(), "", "examples"), &[quote()]), [Code::MissingExamples]);
    assert_eq!(codes(set(swap(), "/examples", json!([])), &[quote()]), [Code::MissingExamples]);

    let wrong_sentence = set(swap(), "/examples/0/sentence", json!("Swap 1 SOL for USDC"));
    assert_eq!(codes(wrong_sentence, &[quote()]), [Code::WrongExample]);

    let no_bound = without(swap(), "/examples/0/inputs", "minOut");
    assert!(codes(no_bound, &[quote()]).contains(&Code::WrongExample));

    let mut unknown = swap();
    unknown.pointer_mut("/examples/0/inputs").unwrap().as_object_mut().unwrap().insert("price".into(), json!("1"));
    assert!(codes(unknown, &[quote()]).contains(&Code::WrongExample));

    let address = set(swap(), "/examples/0/inputs/buy", json!("9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM"));
    let address = set(address, "/examples/0/sentence", json!("Swap 1 SOL for 9WzD…AWWM, receiving at least 9.5"));
    assert_eq!(codes(address, &[quote()]), []);

    assert_eq!(codes(with(quote(), "examples", json!([])), &[swap()]), [Code::WrongExample]);
}

/// A display that says `later` marks a request, so the message of each implementation says it too.
#[test]
fn an_implementation_of_a_request_says_that_it_settles_later() {
    let request = set(
        swap(),
        "/display",
        json!("Swap {inputs.amount} {inputs.sell} for {inputs.buy}, paid later, receiving at least {inputs.minOut}"),
    );
    let request =
        set(request, "/examples/0/sentence", json!("Swap 1 SOL for USDC, paid later, receiving at least 9.5"));
    let later = "swap {inputs.amount} of {inputs.sell} for at least {inputs.minOut} of {inputs.buy}; pool pays later";

    assert_eq!(codes(implementation(), &[request.clone(), quote()]), [Code::UnstatedSettlement]);
    assert_eq!(codes(set(implementation(), "/message", json!(later)), &[request, quote()]), []);
    assert_eq!(codes(set(implementation(), "/message", json!(later)), &[swap(), quote()]), []);
}
