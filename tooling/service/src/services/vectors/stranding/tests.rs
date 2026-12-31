use std::collections::HashMap;
use std::path::Path;

use serde_json::{json, Value};

use intents_client::json::base58;
use intents_compiler::{parse_version, Catalog, Id};
use intents_registry_client::organization_address;
use intents_spec::registry::labels::BookLimit;
use intents_spec::registry::scope::ScopeLock;
use intents_spec::Address;

use super::catalog::{payout_of, Action, Payout, Provider};
use super::model::{sha256, HeldEntry, ScopeModel, UnknownChange};
use super::{book_after, stranding_of, Recipients, Stranding};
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
    let sends =
        Some(Payout { amount: Some(sha256(b"amount")), recipients: vec![sha256(b"to")], sender: sha256(b"from") });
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

/// Whether the text strands the bunker, as the service decides it, whose book holds `held` before it.
fn strands(before: &ScopeModel, text: &[IntentRequest], held: &HashMap<String, String>) -> Option<Stranding> {
    let book = book_after(held.clone(), text, &SYSTEM);
    let recipients = recipients(&book);

    match before.apply(text, &SCOPE) {
        Ok(after) => stranding_of(&after, &actions(), &recipients, &SYSTEM),
        Err(UnknownChange(name)) => Some(Stranding::Unknown(name)),
    }
}

fn recipients(book: &HashMap<String, String>) -> Recipients<'_> {
    Recipients { book, system: base58(&SYSTEM), scope: base58(&SCOPE) }
}

fn empty() -> HashMap<String, String> {
    HashMap::new()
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
    assert_eq!(strands(&scope(&["org:solana.org"]), &[freeze()], &empty()), None);
    assert_eq!(strands(&scope(&[TRANSFER]), &[freeze()], &empty()), None);
}

#[test]
fn a_deny_of_the_publisher_of_every_send_and_every_change_strands_the_bunker() {
    let deny = intent("scope.widen", json!({ "entries": ["deny:org:solana.org"] }));

    assert_eq!(strands(&scope(&["org:solana.org"]), &[deny], &empty()), Some(Stranding::NoPayout));
}

#[test]
fn a_labels_limit_and_a_freeze_strand_a_bunker_with_no_labels_that_cannot_add_one() {
    let labeled = intent("scope.story.sendToLabeled", json!({ "actions": ["solana.org/token.transfer@^1 to"] }));
    let text = [labeled, freeze()];

    assert_eq!(strands(&scope(&[TRANSFER]), &text, &empty()), Some(Stranding::NoLabeledAddresses));
    assert_eq!(strands(&scope(&[TRANSFER]), &text, &book(&[(&LABELED, "wallet")])), None);
    assert_eq!(strands(&scope(&[TRANSFER, "org:solana.org"]), &text, &empty()), None);
}

#[test]
fn a_rule_that_the_delay_holds_back_does_not_count() {
    let delayed = ScopeModel { loosen_delay_hours: 24, ..scope(&["org:solana.org"]) };
    let widen = intent("scope.widen", json!({ "entries": [TRANSFER] }));
    let narrow = intent("scope.narrow", json!({ "remove": ["org:solana.org"] }));

    assert_eq!(strands(&delayed, &[widen.clone(), narrow.clone()], &empty()), Some(Stranding::NoPayout));
    assert_eq!(strands(&scope(&["org:solana.org"]), &[widen, narrow], &empty()), None);
}

#[test]
fn a_follow_or_a_handover_does_not_strand_the_bunker() {
    let deny = intent("scope.widen", json!({ "entries": ["deny:org:solana.org"] }));
    let follow = intent("scope.follow", json!({ "follows": base58(&Address([9; 32])) }));
    let handover = intent("scope.setAuthority", json!({ "newAuthority": base58(&Address([8; 32])) }));

    assert_eq!(strands(&scope(&["org:solana.org"]), &[follow, deny.clone()], &empty()), None);
    assert_eq!(strands(&scope(&["org:solana.org"]), &[deny, handover], &empty()), None);
}

#[test]
fn a_zero_bound_on_every_send_of_a_list_that_allows_less_only_strands_the_bunker() {
    let zero = intent("scope.widen", json!({ "entries": [format!("limit:{TRANSFER} where amount <= 0")] }));
    let narrow_only = intent("scope.setLock", json!({ "lock": "narrowOnly" }));
    let remove = intent("scope.narrow", json!({ "remove": ["org:solana.org"] }));
    let before = scope(&[TRANSFER, "org:solana.org"]);

    assert_eq!(strands(&before, &[zero, remove, narrow_only], &empty()), Some(Stranding::NoPayout));
}

#[test]
fn a_removed_restriction_counts_by_its_text_and_by_its_hash() {
    let held = HeldEntry { hash: Some([7; 32]), ..entry(TRANSFER) };
    let held_by_hash = ScopeModel { restrictions: vec![held], ..scope(&[TRANSFER]) };
    let by_hash =
        intent("scope.narrow", json!({ "remove": [format!("limit:{TRANSFER} entry {}", base58(&Address([7; 32])))] }));
    let by_text = intent("scope.narrow", json!({ "remove": [format!("deny:{TRANSFER}")] }));
    let held_deny = ScopeModel { restrictions: vec![entry(TRANSFER)], ..scope(&[TRANSFER]) };

    assert_eq!(strands(&held_by_hash, &[by_hash, freeze()], &empty()), None);
    assert_eq!(strands(&held_deny, &[by_text, freeze()], &empty()), None);
    assert_eq!(strands(&held_deny, &[freeze()], &empty()), Some(Stranding::NoPayout));
}

#[test]
fn a_change_of_the_scope_that_the_service_does_not_know_is_refused() {
    let unknown = intent("scope.setSomethingNew", json!({}));

    assert_eq!(
        strands(&scope(&["org:solana.org"]), &[unknown], &empty()),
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

fn kind(kind: BookLimit<'_>) -> [u8; 32] {
    kind.value().unwrap()
}

/// How many recipients a limit on `limited` counts in the book that `text` leaves from `held`.
fn counted(held: &HashMap<String, String>, text: &[IntentRequest], limited: BookLimit<'_>) -> usize {
    recipients(&book_after(held.clone(), text, &SYSTEM)).count(&kind(limited))
}

#[test]
fn a_removed_label_leaves_the_book_and_the_system_wallet_does_not_count() {
    let held = book(&[(&LABELED, "wallet"), (&SYSTEM, "wallet")]);
    let remove = label_change("labels.remove", json!({ "addresses": [base58(&LABELED)] }));

    assert_eq!(counted(&held, &[], BookLimit("wallet")), 1);
    assert_eq!(counted(&held, &[remove], BookLimit("wallet")), 0);
}

/// `bunker.open` labels the system wallet and its own scope, and neither counts. A limit counts the
/// entries of its kind. No limit counts an entry of a kind of program account, because funds that a
/// send moves there cannot come back.
#[test]
fn a_limit_counts_the_entries_of_its_kind() {
    let opened = book(&[(&SYSTEM, "wallet"), (&SCOPE, "scope")]);
    let other_scope = Address([6; 32]);
    let add = |kinds: Value| {
        let addresses = [base58(&other_scope), base58(&LABELED)];
        label_change("labels.add", json!({ "addresses": addresses, "labels": ["a", "b"], "kinds": kinds }))
    };
    let wallet = BookLimit("wallet");

    assert_eq!(counted(&opened, &[], wallet), 0);
    assert_eq!(counted(&book(&[(&SCOPE, "wallet")]), &[], wallet), 0);
    assert_eq!(counted(&opened, &[add(json!(["scope", "wallet"]))], wallet), 1);
    assert_eq!(counted(&opened, &[add(json!(["scope"]))], wallet), 1);
    assert_eq!(counted(&opened, &[add(json!(["multisig", "multisig"]))], wallet), 0);
    assert_eq!(counted(&opened, &[add(json!(["multisig", "multisig"]))], BookLimit("multisig")), 0);
    assert_eq!(counted(&opened, &[add(json!(["multisig", "mint"]))], BookLimit("mint")), 1);
}

/// An add that gives a held recipient another kind takes it out of the recipients of a limit on its
/// old kind, so a text that re-kinds the last wallet label and freezes the scope strands the bunker.
#[test]
fn a_label_that_takes_another_kind_leaves_the_recipients_of_its_old_kind() {
    let held = book(&[(&SYSTEM, "wallet"), (&SCOPE, "scope"), (&LABELED, "wallet")]);
    let rekind =
        label_change("labels.add", json!({ "addresses": [base58(&LABELED)], "labels": ["Bob"], "kinds": ["mint"] }));
    let labeled = intent("scope.story.sendToLabeled", json!({ "actions": ["solana.org/token.transfer@^1 to"] }));
    let text = [labeled, freeze()];

    assert_eq!(counted(&held, std::slice::from_ref(&rekind), BookLimit("wallet")), 0);
    assert_eq!(strands(&scope(&[TRANSFER]), &text, &held), None);
    let rekinded = [text[0].clone(), rekind.clone(), text[1].clone()];
    assert_eq!(strands(&scope(&[TRANSFER]), &rekinded, &held), Some(Stranding::NoLabeledAddresses));
    assert!(super::changes_own(&rekind, &SCOPE, &SYSTEM));
}

/// A freshly opened bunker whose every send must go to a labeled address, and that can neither
/// label one nor loosen its scope, strands: its book holds only itself and its own scope.
#[test]
fn a_labels_limit_on_a_freshly_opened_bunker_strands_it() {
    let labeled = intent("scope.story.sendToLabeled", json!({ "actions": ["solana.org/token.transfer@^1 to"] }));
    let text = [labeled, freeze()];
    let opened = book(&[(&SYSTEM, "wallet"), (&SCOPE, "scope")]);

    assert_eq!(strands(&scope(&[TRANSFER]), &text, &opened), Some(Stranding::NoLabeledAddresses));
}

/// A limit of another kind counts the entries of that kind, so a book of multisig labels does not
/// let a wallet limit pay anyone.
#[test]
fn a_wallet_limit_does_not_count_a_multisig_label() {
    let multisig = book(&[(&LABELED, "multisig")]);
    let entries = [format!("limit:{TRANSFER} where to in label book as wallet")];
    let text = [intent("scope.widen", json!({ "entries": entries })), freeze()];
    let multisig_limit = [format!("limit:{TRANSFER} where to in label book as multisig")];
    let multisig_text = [intent("scope.widen", json!({ "entries": multisig_limit })), freeze()];

    assert_eq!(strands(&scope(&[TRANSFER]), &text, &multisig), Some(Stranding::NoLabeledAddresses));
    assert_eq!(strands(&scope(&[TRANSFER]), &multisig_text, &multisig), Some(Stranding::NoLabeledAddresses));
}

/// A scope of a send limited to multisig labels that can add a label, and a book of a wallet and a
/// multisig.
fn multisig_sends() -> (ScopeModel, HashMap<String, String>) {
    let limited = format!("{TRANSFER} where to in label book as multisig");
    let widen = intent("scope.widen", json!({ "entries": [limited] }));
    let before = scope(&["interface:solana.org/labels.add@^1"]).apply(&[widen], &SCOPE).unwrap();
    let held = book(&[(&LABELED, "wallet"), (&Address([7; 32]), "multisig")]);

    (before, held)
}

/// An entry has one kind, so two label book limits of different kinds on one input never hold
/// together, whether they come from an allow entry and a restriction, from two restrictions, or from
/// one entry.
#[test]
fn two_label_book_limits_of_different_kinds_on_one_input_pay_nobody() {
    let (before, held) = multisig_sends();
    let labeled = intent("scope.story.sendToLabeled", json!({ "actions": ["solana.org/token.transfer@^1 to"] }));
    assert!(strands(&before, &[labeled, freeze()], &held).is_some());

    let restrict = |kind: &str| format!("limit:{TRANSFER} where to in label book as {kind}");
    let two = intent("scope.widen", json!({ "entries": [restrict("wallet"), restrict("mint")] }));
    let held_both = book(&[(&LABELED, "wallet"), (&Address([7; 32]), "mint")]);
    assert!(strands(&scope(&[TRANSFER]), &[two, freeze()], &held_both).is_some());

    let one = format!("limit:{TRANSFER} where to in label book as wallet and to in label book as mint");
    let one = intent("scope.widen", json!({ "entries": [one] }));
    assert!(strands(&scope(&[TRANSFER]), &[one, freeze()], &held_both).is_some());

    let same = format!("limit:{TRANSFER} where to in label book as wallet and to in label book as wallet");
    let same = intent("scope.widen", json!({ "entries": [same] }));
    assert_eq!(strands(&scope(&[TRANSFER]), &[same, freeze()], &held_both), None);
}

/// Two `==` limits on one input that fix different addresses pass no send, and an `==` limit with a
/// label book limit on the same input passes only when the book labels that address with the kind.
#[test]
fn an_equal_limit_combines_with_the_other_limits_on_its_input() {
    let alice = Address([8; 32]);
    let to = |address: &Address| format!("{TRANSFER} where to == {}", base58(address));
    let widen = intent("scope.widen", json!({ "entries": [to(&alice)] }));
    let before = scope(&[]).apply(&[widen], &SCOPE).unwrap();

    let bob = intent("scope.widen", json!({ "entries": [format!("limit:{}", to(&LABELED))] }));
    assert_eq!(strands(&before, &[bob, freeze()], &empty()), Some(Stranding::NoPayout));

    let wallet =
        intent("scope.widen", json!({ "entries": [format!("limit:{TRANSFER} where to in label book as wallet")] }));
    let text = [wallet, freeze()];
    let others = book(&[(&LABELED, "wallet")]);
    assert_eq!(strands(&before, &text, &others), Some(Stranding::NoLabeledAddresses));
    assert_eq!(strands(&before, &text, &book(&[(&alice, "mint")])), Some(Stranding::NoLabeledAddresses));
    assert_eq!(strands(&before, &text, &book(&[(&alice, "wallet")])), None);
}

/// The sender of a payout is always the vault, so a label book limit on it holds only for the kind
/// of the vault's own entry.
#[test]
fn a_label_book_limit_on_the_sender_reads_the_vaults_own_entry() {
    let limit = |kind: &str| [format!("limit:{TRANSFER} where from in label book as {kind}")];
    let text = |kind: &str| [intent("scope.widen", json!({ "entries": limit(kind) })), freeze()];
    let opened = book(&[(&SYSTEM, "wallet"), (&SCOPE, "scope")]);

    assert_eq!(strands(&scope(&[TRANSFER]), &text("scope"), &opened), Some(Stranding::NoLabeledAddresses));
    assert_eq!(strands(&scope(&[TRANSFER]), &text("wallet"), &opened), None);
}

/// An interface with two address inputs that are neither a signer nor the sender, and with no
/// `inflow`, treats both as the recipient. An `inflow` of the outflow's mint names the recipient.
#[test]
fn the_recipient_is_the_inflow_of_the_same_mint_or_every_candidate() {
    let interface = |inflow: &str| {
        format!(
            r#"{{ "spec": "intents@1", "kind": "interface", "id": "solana.org/test.pay", "version": "1.0.0",
                 "inputs": [
                   {{ "name": "from", "type": "address", "signer": true }},
                   {{ "name": "memoAccount", "type": "address" }},
                   {{ "name": "to", "type": "address" }},
                   {{ "name": "mint", "type": "mint" }},
                   {{ "name": "amount", "type": "u64" }}
                 ],
                 "outputs": [], "display": "Pay {{inputs.amount}} {{inputs.mint}} to {{inputs.to}} with {{inputs.memoAccount}}",
                 "postConditions": [
                   {{ "outflow": {{ "from": "{{inputs.from}}", "mint": "{{inputs.mint}}", "max": "{{inputs.amount}}" }} }}{inflow}
                 ] }}"#
        )
    };
    let compile = |text: String| {
        let mut catalog = Catalog::default().with_publisher("solana.org", organization_address("solana.org").unwrap());
        catalog.compile_interface(&text).unwrap().bytes.clone()
    };
    let recipients = |text: String| payout_of(&compile(text)).map(|payout| payout.recipients);

    assert_eq!(recipients(interface("")), Some(vec![sha256(b"memoAccount"), sha256(b"to")]));
    let inflow = r#", { "inflow": { "to": "{inputs.to}", "mint": "{inputs.mint}", "min": "{inputs.amount}" } }"#;
    assert_eq!(recipients(interface(inflow)), Some(vec![sha256(b"to")]));
}

/// The builder refuses a label book limit that names no kind, so the model reads it as a limit that
/// no send passes.
#[test]
fn a_label_book_limit_without_a_kind_passes_no_send() {
    let bare = format!("limit:{TRANSFER} where to in label book");
    let text = [intent("scope.widen", json!({ "entries": [bare] })), freeze()];

    assert_eq!(strands(&scope(&[TRANSFER]), &text, &book(&[(&LABELED, "wallet")])), Some(Stranding::NoPayout));
}

/// A limit to a kind of program account on an input that is not the recipient, such as the
/// multisig of a vote, holds for such an entry, so it strands nothing.
#[test]
fn a_multisig_limit_on_another_input_holds_for_a_multisig_label() {
    let memo = format!("limit:{TRANSFER} where memo in label book as multisig");
    let text = [intent("scope.widen", json!({ "entries": [memo] })), freeze()];

    assert_eq!(strands(&scope(&[TRANSFER]), &text, &book(&[(&LABELED, "multisig")])), None);
    assert_eq!(
        strands(&scope(&[TRANSFER]), &text, &book(&[(&LABELED, "wallet")])),
        Some(Stranding::NoLabeledAddresses)
    );
}

#[test]
fn a_story_that_keeps_only_a_publisher_without_payouts_strands_the_bunker() {
    let only = intent("scope.story.onlyPublisher", json!({ "organizations": ["chewing.glass"] }));
    let kept = intent("scope.story.onlyPublisher", json!({ "organizations": ["solana.org"] }));
    let before = scope(&["org:solana.org", "org:chewing.glass"]);

    assert_eq!(strands(&before, &[only], &empty()), Some(Stranding::NoPayout));
    assert_eq!(strands(&before, &[kept], &empty()), None);
}

#[test]
fn the_freeze_and_lock_stories_tighten_the_lock() {
    let frozen = intent("scope.story.freeze", json!({}));
    let deny = intent("scope.widen", json!({ "entries": ["deny:org:solana.org"] }));

    assert_eq!(strands(&scope(&["org:solana.org"]), std::slice::from_ref(&frozen), &empty()), None);
    assert_eq!(strands(&scope(&["org:solana.org"]), &[deny, frozen], &empty()), Some(Stranding::NoPayout));
    assert_eq!(strands(&scope(&["org:solana.org"]), &[intent("scope.story.allowLessOnly", json!({}))], &empty()), None);
    assert_eq!(strands(&scope(&["org:solana.org"]), &[intent("scope.story.stopFollowing", json!({}))], &empty()), None);
}

/// A first cap turns the guard on, which tightens the scope. It applies under `narrowOnly`, a frozen
/// scope refuses it, and neither state strands the bunker.
#[test]
fn a_guard_rule_that_turns_the_guard_on_is_a_known_tightening() {
    let cap = intent("guard.limitOutflow", json!({ "mint": "11111111111111111111111111111111", "amount": "1" }));

    for lock in [ScopeLock::Editable, ScopeLock::NarrowOnly, ScopeLock::Frozen] {
        let before = ScopeModel { lock, ..scope(&["org:solana.org"]) };

        assert_eq!(strands(&before, std::slice::from_ref(&cap), &empty()), None, "{lock:?}");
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
        assert_eq!(strands(&scope(&["org:solana.org"]), &[intent(name, json!({}))], &empty()), None, "{name}");
    }
}
