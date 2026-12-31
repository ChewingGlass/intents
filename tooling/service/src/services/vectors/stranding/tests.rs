use std::collections::HashMap;
use std::path::Path;

use serde_json::{json, Value};

use intents_client::json::base58;
use intents_compiler::{parse_version, Catalog, Id};
use intents_registry_client::organization_address;
use intents_spec::registry::scope::ScopeLock;
use intents_spec::Address;

use super::catalog::{payout_of, Action, Payout, Provider};
use super::model::{sha256, HeldEntry, ScopeModel, UnknownChange};
use super::{recipients_after, stranding_of, Stranding};
use crate::requests::plan::IntentRequest;

const SCOPE: Address = Address([3; 32]);
const SYSTEM: Address = Address([4; 32]);
const LABELED: Address = Address([5; 32]);
const TRANSFER: &str = "interface:solana.org/token.transfer@^1";

/// The compiled interface at `path`, after the read interfaces that it names.
fn compiled(path: &str) -> Vec<u8> {
    let definitions =
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/solana.org/compiled/interfaces"));
    let read = |path: &str| std::fs::read_to_string(definitions.join(path)).unwrap();
    let mut catalog = Catalog::default().with_publisher("solana.org", organization_address("solana.org").unwrap());
    for reads in ["token/swap/quote.json", "token/swap/route.json"] {
        catalog.compile_interface(&read(reads)).unwrap();
    }

    catalog.compile_interface(&read(path)).unwrap().bytes.clone()
}

fn provider(implementation: &str, interface: &str) -> Provider {
    Provider {
        id: Id::parse(implementation).unwrap(),
        version: parse_version("1.0.0").unwrap(),
        interface: Id::parse(interface).unwrap(),
        interface_major: 1,
    }
}

fn action(interface: &str, implementation: &str, payout: Option<Payout>) -> Action {
    Action { id: Id::parse(interface).unwrap(), payout, providers: vec![provider(implementation, interface)] }
}

/// A send that pays out, the scope's own changes, and the action that adds a label.
fn actions() -> Vec<Action> {
    let sends = Some(Payout { amount: Some(sha256(b"amount")) });
    let change = |name: &str| action(&format!("solana.org/{name}"), &format!("solana.org/intents.{name}"), None);

    vec![
        action("solana.org/token.transfer", "solana.org/system.token.transfer", sends),
        change("scope.widen"),
        change("scope.narrow"),
        change("scope.setLock"),
        change("labels.add"),
    ]
}

fn entry(rule: &str) -> HeldEntry {
    HeldEntry { rule: rule.to_owned(), limits: Vec::new(), hash: None }
}

fn scope(allows: &[&str]) -> ScopeModel {
    ScopeModel {
        lock: ScopeLock::Editable,
        authority: SYSTEM,
        follows: None,
        loosen_delay_hours: 0,
        allows: allows.iter().map(|rule| entry(rule)).collect(),
        restrictions: Vec::new(),
    }
}

fn intent(name: &str, inputs: Value) -> IntentRequest {
    let mut inputs = inputs.as_object().cloned().unwrap();
    inputs.insert("scope".to_owned(), json!(base58(&SCOPE)));

    IntentRequest { interface: format!("solana.org/{name}@^1"), inputs, ..IntentRequest::default() }
}

fn freeze() -> IntentRequest {
    intent("scope.setLock", json!({ "lock": "frozen" }))
}

/// Whether the text strands the bunker, as the service decides it, with `labeled` addresses in its
/// book.
fn strands(before: &ScopeModel, text: &[IntentRequest], labeled: usize) -> Option<Stranding> {
    match before.apply(text, &SCOPE) {
        Ok(after) => stranding_of(&after, &actions(), labeled, &SYSTEM),
        Err(UnknownChange(name)) => Some(Stranding::Unknown(name)),
    }
}

#[test]
fn a_payout_is_read_from_the_compiled_postconditions() {
    let transfer = payout_of(&compiled("token/transfer.json")).map(|payout| payout.amount);
    let transfer_all = payout_of(&compiled("token/transferAll.json")).map(|payout| payout.amount);

    assert_eq!(transfer, Some(Some(sha256(b"amount"))));
    assert_eq!(transfer_all, Some(None));
    for unpaid in ["token/swap.json", "token/burn.json", "scope/widen.json", "vector/close.json"] {
        assert!(payout_of(&compiled(unpaid)).is_none(), "{unpaid}");
    }
}

#[test]
fn a_freeze_of_a_bunker_that_can_send_does_not_strand_it() {
    assert_eq!(strands(&scope(&["org:solana.org"]), &[freeze()], 0), None);
    assert_eq!(strands(&scope(&[TRANSFER]), &[freeze()], 0), None);
}

#[test]
fn a_deny_of_the_publisher_of_every_send_and_every_change_strands_the_bunker() {
    let deny = intent("scope.widen", json!({ "entries": ["deny:org:solana.org"] }));

    assert_eq!(strands(&scope(&["org:solana.org"]), &[deny], 0), Some(Stranding::NoPayout));
}

#[test]
fn a_labels_limit_and_a_freeze_strand_a_bunker_with_no_labels_that_cannot_add_one() {
    let labeled = intent("scope.story.sendToLabeled", json!({ "actions": ["solana.org/token.transfer@^1 to"] }));
    let text = [labeled, freeze()];

    assert_eq!(strands(&scope(&[TRANSFER]), &text, 0), Some(Stranding::NoLabeledAddresses));
    assert_eq!(strands(&scope(&[TRANSFER]), &text, 1), None);
    assert_eq!(strands(&scope(&[TRANSFER, "org:solana.org"]), &text, 0), None);
}

#[test]
fn a_rule_that_the_delay_holds_back_does_not_count() {
    let delayed = ScopeModel { loosen_delay_hours: 24, ..scope(&["org:solana.org"]) };
    let widen = intent("scope.widen", json!({ "entries": [TRANSFER] }));
    let narrow = intent("scope.narrow", json!({ "remove": ["org:solana.org"] }));

    assert_eq!(strands(&delayed, &[widen.clone(), narrow.clone()], 0), Some(Stranding::NoPayout));
    assert_eq!(strands(&scope(&["org:solana.org"]), &[widen, narrow], 0), None);
}

#[test]
fn a_follow_or_a_handover_does_not_strand_the_bunker() {
    let deny = intent("scope.widen", json!({ "entries": ["deny:org:solana.org"] }));
    let follow = intent("scope.follow", json!({ "follows": base58(&Address([9; 32])) }));
    let handover = intent("scope.setAuthority", json!({ "newAuthority": base58(&Address([8; 32])) }));

    assert_eq!(strands(&scope(&["org:solana.org"]), &[follow, deny.clone()], 0), None);
    assert_eq!(strands(&scope(&["org:solana.org"]), &[deny, handover], 0), None);
}

#[test]
fn a_zero_bound_on_every_send_of_a_list_that_allows_less_only_strands_the_bunker() {
    let zero = intent("scope.widen", json!({ "entries": [format!("limit:{TRANSFER} where amount <= 0")] }));
    let narrow_only = intent("scope.setLock", json!({ "lock": "narrowOnly" }));
    let remove = intent("scope.narrow", json!({ "remove": ["org:solana.org"] }));
    let before = scope(&[TRANSFER, "org:solana.org"]);

    assert_eq!(strands(&before, &[zero, remove, narrow_only], 0), Some(Stranding::NoPayout));
}

#[test]
fn a_removed_restriction_counts_by_its_text_and_by_its_hash() {
    let held = HeldEntry { hash: Some([7; 32]), ..entry(TRANSFER) };
    let held_by_hash = ScopeModel { restrictions: vec![held], ..scope(&[TRANSFER]) };
    let by_hash =
        intent("scope.narrow", json!({ "remove": [format!("limit:{TRANSFER} entry {}", base58(&Address([7; 32])))] }));
    let by_text = intent("scope.narrow", json!({ "remove": [format!("deny:{TRANSFER}")] }));
    let held_deny = ScopeModel { restrictions: vec![entry(TRANSFER)], ..scope(&[TRANSFER]) };

    assert_eq!(strands(&held_by_hash, &[by_hash, freeze()], 0), None);
    assert_eq!(strands(&held_deny, &[by_text, freeze()], 0), None);
    assert_eq!(strands(&held_deny, &[freeze()], 0), Some(Stranding::NoPayout));
}

#[test]
fn a_change_of_the_scope_that_the_service_does_not_know_is_refused() {
    let unknown = intent("scope.setSomethingNew", json!({}));

    assert_eq!(
        strands(&scope(&["org:solana.org"]), &[unknown], 0),
        Some(Stranding::Unknown("solana.org/scope.setSomethingNew@^1".to_owned()))
    );
}

/// A book of the system wallet and the labels that `entries` give each address.
fn book(entries: &[(&Address, &str)]) -> HashMap<String, String> {
    entries.iter().map(|(address, kind)| (base58(address), (*kind).to_owned())).collect()
}

fn label_change(name: &str, inputs: Value) -> IntentRequest {
    let mut inputs = inputs.as_object().cloned().unwrap();
    inputs.insert("owner".to_owned(), json!(base58(&SYSTEM)));

    IntentRequest { interface: format!("solana.org/{name}@^1"), inputs, ..IntentRequest::default() }
}

#[test]
fn a_removed_label_leaves_the_book_and_the_system_wallet_does_not_count() {
    let held = book(&[(&LABELED, "wallet"), (&SYSTEM, "wallet")]);
    let remove = label_change("labels.remove", json!({ "addresses": [base58(&LABELED)] }));

    assert_eq!(recipients_after(held.clone(), &[], &SYSTEM, &SCOPE), 1);
    assert_eq!(recipients_after(held, &[remove], &SYSTEM, &SCOPE), 0);
}

/// `bunker.open` labels the system wallet and its own scope. Neither is a recipient whose funds can
/// come back, so a new book holds no recipient, and an entry of the kind `scope` never counts.
#[test]
fn the_own_scope_and_an_entry_of_the_kind_scope_or_multisig_are_not_recipients() {
    let opened = book(&[(&SYSTEM, "wallet"), (&SCOPE, "scope")]);
    let other_scope = Address([6; 32]);
    let add = |kinds: Value| {
        let addresses = [base58(&other_scope), base58(&LABELED)];
        label_change("labels.add", json!({ "addresses": addresses, "labels": ["a", "b"], "kinds": kinds }))
    };

    assert_eq!(recipients_after(opened.clone(), &[], &SYSTEM, &SCOPE), 0);
    assert_eq!(recipients_after(book(&[(&SCOPE, "wallet")]), &[], &SYSTEM, &SCOPE), 0);
    assert_eq!(recipients_after(opened.clone(), &[add(json!(["scope", "wallet"]))], &SYSTEM, &SCOPE), 1);
    assert_eq!(recipients_after(opened.clone(), &[add(json!(["scope"]))], &SYSTEM, &SCOPE), 1);
    assert_eq!(recipients_after(opened, &[add(json!(["multisig", "multisig"]))], &SYSTEM, &SCOPE), 0);
}

/// A freshly opened bunker whose every send must go to a labeled address, and that can neither
/// label one nor loosen its scope, strands: its book holds only itself and its own scope.
#[test]
fn a_labels_limit_on_a_freshly_opened_bunker_strands_it() {
    let labeled = intent("scope.story.sendToLabeled", json!({ "actions": ["solana.org/token.transfer@^1 to"] }));
    let text = [labeled, freeze()];
    let recipients = recipients_after(book(&[(&SYSTEM, "wallet"), (&SCOPE, "scope")]), &text, &SYSTEM, &SCOPE);

    assert_eq!(strands(&scope(&[TRANSFER]), &text, recipients), Some(Stranding::NoLabeledAddresses));
}

#[test]
fn a_story_that_keeps_only_a_publisher_without_payouts_strands_the_bunker() {
    let only = intent("scope.story.onlyPublisher", json!({ "organizations": ["chewing.glass"] }));
    let kept = intent("scope.story.onlyPublisher", json!({ "organizations": ["solana.org"] }));
    let before = scope(&["org:solana.org", "org:chewing.glass"]);

    assert_eq!(strands(&before, &[only], 0), Some(Stranding::NoPayout));
    assert_eq!(strands(&before, &[kept], 0), None);
}

#[test]
fn the_freeze_and_lock_stories_tighten_the_lock() {
    let frozen = intent("scope.story.freeze", json!({}));
    let deny = intent("scope.widen", json!({ "entries": ["deny:org:solana.org"] }));

    assert_eq!(strands(&scope(&["org:solana.org"]), std::slice::from_ref(&frozen), 0), None);
    assert_eq!(strands(&scope(&["org:solana.org"]), &[deny, frozen], 0), Some(Stranding::NoPayout));
    assert_eq!(strands(&scope(&["org:solana.org"]), &[intent("scope.story.allowLessOnly", json!({}))], 0), None);
    assert_eq!(strands(&scope(&["org:solana.org"]), &[intent("scope.story.stopFollowing", json!({}))], 0), None);
}

/// A first cap turns the guard on, which tightens the scope. It applies under `narrowOnly`, a frozen
/// scope refuses it, and neither state strands the bunker.
#[test]
fn a_guard_rule_that_turns_the_guard_on_is_a_known_tightening() {
    let cap = intent("guard.limitOutflow", json!({ "mint": "11111111111111111111111111111111", "amount": "1" }));

    for lock in [ScopeLock::Editable, ScopeLock::NarrowOnly, ScopeLock::Frozen] {
        let before = ScopeModel { lock, ..scope(&["org:solana.org"]) };

        assert_eq!(strands(&before, std::slice::from_ref(&cap), 0), None, "{lock:?}");
    }
}

/// The service refuses a text with an interface that the model does not know, so the model knows each
/// published guard action, such as the cancel of a schedule.
#[test]
fn every_published_guard_action_is_a_known_change() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../definitions/solana.org/interfaces/guard.json");
    let published: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let names: Vec<&String> = published["interfaces"].as_object().unwrap().keys().collect();

    assert!(names.iter().any(|name| *name == "guard.cancelSchedule"));
    for name in names {
        assert_eq!(strands(&scope(&["org:solana.org"]), &[intent(name, json!({}))], 0), None, "{name}");
    }
}
