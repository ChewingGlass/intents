//! The `solana.org/intents.scope.story.*` actions: each builds one entry from typed inputs with
//! `AddScopeEntry`, and widens the scope as `scope.widen` does. Each test checks the stored entry,
//! the signed text, and that the lock and the loosening delay hold as for a widen.
#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use intents_spec::registry::labels::BookLimit;
use intents_spec::registry::scope::{EntryEffect, EntryForm, Scope, ScopeLock, ScopeOp};
use intents_spec::wire::{Checked, PodU16};

use super::scope_changes::{amount, rule_entry, ScopeChanges};
use super::*;

const SOL_MINT: &str = "11111111111111111111111111111111";

macro_rules! story_definitions {
    ($name:literal) => {
        (
            include_str!(concat!(
                "../../../../../../definitions/solana.org/compiled/interfaces/scope/story/",
                $name,
                ".json"
            )),
            include_str!(concat!(
                "../../../../../../definitions/solana.org/compiled/implementations/intents/scope/story/",
                $name,
                ".json"
            )),
        )
    };
}

/// A scope whose authority is the wallet's system address, with one rule of another organization.
fn changes_for(definitions: (&'static str, &'static str)) -> (ScopeChanges, Address, Address) {
    let mut changes = ScopeChanges::new(definitions).unwrap();
    let scope = changes.payer_scope(vec![rule_entry("org:solana.foundation")]).unwrap();
    let vault = changes.vault();

    (changes, scope, vault)
}

#[test]
fn allow_publisher_adds_the_organization_rule() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("allowPublisher"));
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}","organization":"solana.org"}}"#);
    let text = changes.run_named("scope.story.allowPublisher", &inputs).unwrap();

    assert!(text.contains("allow every action that solana.org publishes, now or later"), "{text}");
    assert!(text.contains(r#"add rule "org:solana.org""#), "{text}");
    assert!(text.contains("pay at most 0.005 SOL of rent"), "{text}");
    let mut rules = changes.stored(&scope).unwrap().rules;
    rules.sort_unstable();
    assert_eq!(rules, ["org:solana.foundation", "org:solana.org"]);
}

#[test]
fn allow_action_and_allow_provider_add_their_rules() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("allowAction"));
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}","action":"solana.org/token.transfer@^1"}}"#);
    let text = changes.run_named("scope.story.allowAction", &inputs).unwrap();

    assert!(text.contains(r#"add rule "interface:solana.org/token.transfer@^1""#), "{text}");
    assert!(changes.stored(&scope).unwrap().rules.contains(&"interface:solana.org/token.transfer@^1".to_owned()));

    let (mut changes, scope, vault) = changes_for(story_definitions!("allowProvider"));
    let provider = "solana.org/system.token.transfer@1.0.0";
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}","provider":"{provider}"}}"#);
    let text = changes.run_named("scope.story.allowProvider", &inputs).unwrap();

    assert!(text.contains(&format!(r#"add rule "impl:{provider}""#)), "{text}");
}

#[test]
fn send_to_labeled_adds_a_label_book_limit_on_the_recipient() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("sendToLabeled"));
    let inputs =
        format!(r#"{{"authority":"{vault}","scope":"{scope}","actions":["solana.org/token.transfer@^1 to"]}}"#);
    let text = changes.run_named("scope.story.sendToLabeled", &inputs).unwrap();

    assert!(text.contains(r#"let "solana.org/token.transfer@^1 to" in scope"#), "{text}");
    assert!(text.contains("pay only an address that the bunker's label book holds as a wallet"), "{text}");
    let data = changes.setup.svm.get_account(&scope).unwrap().data;
    let stored = Scope::parse(&data).unwrap();
    let limits: Vec<_> = stored.entries.iter().flat_map(|entry| entry.limits().unwrap().to_vec()).collect();
    assert_eq!(limits.iter().map(|limit| limit.op()).collect::<Vec<_>>(), [Ok(ScopeOp::InLabelBook)]);
    let to = solana_sha256_hasher::hash(b"to").to_bytes();
    assert_eq!(limits.iter().map(|limit| limit.input).collect::<Vec<_>>(), [to]);
    let wallet = BookLimit::Kind("wallet").value().unwrap();
    assert_eq!(limits.iter().map(|limit| limit.value).collect::<Vec<_>>(), [wallet]);
    let effects: Vec<_> = stored.entries.iter().map(|entry| entry.effect().unwrap()).collect();
    assert_eq!(effects, [EntryEffect::Allow, EntryEffect::Restrict]);
}

/// A restriction tightens, so a story that adds one applies at once under a delay and a narrow-only
/// lock.
#[test]
fn send_to_labeled_applies_at_once_under_a_delay_and_a_narrow_only_lock() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("sendToLabeled"));
    changes.edit_header(&scope, |header| header.loosen_delay_hours = PodU16::new(24)).unwrap();
    changes.edit_header(&scope, |header| header.lock = Checked::new(ScopeLock::NarrowOnly)).unwrap();
    let inputs =
        format!(r#"{{"authority":"{vault}","scope":"{scope}","actions":["solana.org/token.transfer@^1 to"]}}"#);
    changes.run_named("scope.story.sendToLabeled", &inputs).unwrap();

    assert_eq!(changes.stored(&scope).unwrap().rules.len(), 2);
}

#[test]
fn block_action_and_block_provider_add_denies() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("blockAction"));
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}","action":"chewing.glass/vault.deposit@^1"}}"#);
    let text = changes.run_named("scope.story.blockAction", &inputs).unwrap();
    assert!(text.contains(r#"add restriction "deny:interface:chewing.glass/vault.deposit@^1""#), "{text}");
    assert!(text.contains("whichever rule allows it"), "{text}");
    let data = changes.setup.svm.get_account(&scope).unwrap().data;
    let forms: Vec<_> = Scope::parse(&data).unwrap().entries.iter().map(|entry| entry.form().unwrap()).collect();
    assert_eq!(forms, [EntryForm::Allow(&[]), EntryForm::Deny]);

    let (mut changes, scope, vault) = changes_for(story_definitions!("blockProvider"));
    let provider = "solana.org/system.token.transfer@1.0.0";
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}","provider":"{provider}"}}"#);
    let text = changes.run_named("scope.story.blockProvider", &inputs).unwrap();
    assert!(text.contains(&format!(r#"add restriction "deny:impl:{provider}""#)), "{text}");
}

/// The stored entry is the one that `scope.widen` stores for the same text.
#[test]
fn limit_send_prints_the_amount_in_its_mints_decimals() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("limitSend"));
    let inputs = format!(
        r#"{{"authority":"{vault}","scope":"{scope}","actions":["solana.org/token.transfer@^1 amount mint"],"amount":"1500000000","mint":"{SOL_MINT}"}}"#
    );
    let text = changes.run_named("scope.story.limitSend", &inputs).unwrap();

    assert!(text.contains("move only SOL, at most 1.5 each time"), "{text}");
    let stored = changes.stored(&scope).unwrap();
    assert!(stored.rules.contains(&"interface:solana.org/token.transfer@^1".to_owned()));
    assert!(stored.limit_values.contains(&amount(1_500_000_000)));
    assert!(stored.limit_values.contains(&[0; 32]));
}

/// The cost of a story against `scope.widen` of the same entry, in the whole transaction.
#[test]
fn measure_a_story_against_a_widen_of_the_same_entry() {
    let entry = format!("limit:interface:solana.org/token.transfer@^1 where amount <= 1.5 and mint == {SOL_MINT}");
    let mut widen = ScopeChanges::new(super::scope_changes::widen_definitions()).unwrap();
    let scope = widen.payer_scope(vec![rule_entry("org:solana.foundation")]).unwrap();
    let vault = widen.vault();
    widen
        .run_named("scope.widen", &format!(r#"{{"authority":"{vault}","scope":"{scope}","entries":["{entry}"]}}"#))
        .unwrap();

    let (mut story, scope, vault) = changes_for(story_definitions!("limitSend"));
    let inputs = format!(
        r#"{{"authority":"{vault}","scope":"{scope}","actions":["solana.org/token.transfer@^1 amount mint"],"amount":"1500000000","mint":"{SOL_MINT}"}}"#
    );
    story.run_named("scope.story.limitSend", &inputs).unwrap();

    println!(
        "MEASURE scope story limitSend: {} CU, {} CU for scope.widen of the same entry",
        story.last_units, widen.last_units
    );
}

/// A value holds one word, so it cannot add a limit to the rule that the implementation states.
#[test]
fn a_value_with_a_space_is_refused() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("allowPublisher"));
    let inputs =
        format!(r#"{{"authority":"{vault}","scope":"{scope}","organization":"solana.org where amount <= 1"}}"#);
    let refused = changes.run_named("scope.story.allowPublisher", &inputs).unwrap_err();

    assert!(refused.to_string().contains("badEntryValue"), "{refused}");
}

#[test]
fn a_story_waits_for_the_loosening_delay_and_the_lock_refuses_it() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("allowPublisher"));
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}","organization":"solana.org"}}"#);
    changes.edit_header(&scope, |header| header.loosen_delay_hours = PodU16::new(24)).unwrap();
    changes.run_named("scope.story.allowPublisher", &inputs).unwrap();
    assert_eq!(changes.stored(&scope).unwrap().rules, ["org:solana.foundation"]);
    let early = changes.run_named("scope.story.allowPublisher", &inputs).unwrap_err();
    assert!(early.is(registry::RegistryError::ScopeChangeNotReady), "{early}");

    changes.edit_header(&scope, |header| header.lock = Checked::new(ScopeLock::NarrowOnly)).unwrap();
    let locked = changes.run_named("scope.story.allowPublisher", &inputs).unwrap_err();
    assert!(locked.is(registry::RegistryError::ScopeLocked), "{locked}");
}

/// An interface whose amount is in SOL reads the limit in SOL's decimals, so a story that prints the
/// amount in USDC's decimals is refused.
#[test]
fn a_story_amount_in_another_mint_than_the_limit_is_refused() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("limitSend"));
    let usdc = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
    crate::token::set_mint(&mut changes.setup.svm, &usdc, 6).unwrap();
    let mut catalog = crate::intents::catalog(&changes.setup.published.organization);
    let compiled = catalog.compile_interface(include_str!("fixed-mint-pay-interface.json")).unwrap();
    let (name, bytes) = (compiled.id.name.clone(), compiled.bytes.clone());
    changes.setup.published.organization.publish_head(&mut changes.setup.svm, &name, &bytes).unwrap();

    let inputs = format!(
        r#"{{"authority":"{vault}","scope":"{scope}","actions":["solana.org/test.fixedMintPay@^1 amount mint"],"amount":"1500000","mint":"{usdc}"}}"#
    );
    let refused = changes.run_named("scope.story.limitSend", &inputs).unwrap_err();

    assert!(refused.to_string().contains("amountUnit"), "{refused}");
}

/// A token amount prints at the token's decimals, and the limit reads it at the same decimals.
#[test]
fn limit_send_of_a_token_prints_the_amount_at_the_tokens_decimals() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("limitSend"));
    let usdc = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
    crate::token::set_mint(&mut changes.setup.svm, &usdc, 6).unwrap();
    let inputs = format!(
        r#"{{"authority":"{vault}","scope":"{scope}","actions":["solana.org/token.transfer@^1 amount mint"],"amount":"2500000","mint":"{usdc}"}}"#
    );
    let text = changes.run_named("scope.story.limitSend", &inputs).unwrap();

    assert!(text.contains("at most 2.5 each time"), "{text}");
    assert!(changes.stored(&scope).unwrap().limit_values.contains(&amount(2_500_000)));
}

/// A value is one word of the rule, so a separator, a quote, a slash or a non-ASCII letter cannot
/// end the rule or add a limit. Each one is refused, and the scope keeps its rules.
#[test]
fn a_value_with_a_separator_a_quote_a_slash_or_a_non_ascii_letter_is_refused() {
    for organization in ["solana.org;x", "solana\"org", "solana.org/x", "sölana.org", "solana.org where"] {
        let (mut changes, scope, vault) = changes_for(story_definitions!("allowPublisher"));
        let inputs = serde_json::json!({ "authority": vault.to_string(), "scope": scope.to_string(), "organization": organization });
        let refused = changes.run_named("scope.story.allowPublisher", &inputs.to_string()).unwrap_err();

        let text = refused.to_string();
        assert!(text.contains("badScopeRule") || text.contains("badEntryValue"), "{organization}: {text}");
        assert_eq!(changes.stored(&scope).unwrap().rules, ["org:solana.foundation"]);
    }
}

/// The six sends of a default scope take the labeled addresses restriction in one text: the signed
/// text and the builder's result each fit their budget.
#[test]
fn send_to_labeled_restricts_six_sends_in_one_text() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("sendToLabeled"));
    for document in [
        include_str!("../../../../../../definitions/solana.org/compiled/interfaces/token/mint.json"),
        include_str!("../../../../../../definitions/solana.org/compiled/interfaces/token/netPayment.json"),
        include_str!("../../../../../../definitions/solana.org/compiled/interfaces/token/payment.json"),
        include_str!("../../../../../../definitions/solana.org/compiled/interfaces/token/paymentAll.json"),
        include_str!("../../../../../../definitions/solana.org/compiled/interfaces/token/transferAll.json"),
    ] {
        changes.publish_interface(document).unwrap();
    }

    let sends = ["mint", "netPayment", "payment", "paymentAll", "transfer", "transferAll"];
    let items: Vec<String> = sends.iter().map(|name| format!("solana.org/token.{name}@^1 to")).collect();
    let inputs = serde_json::json!({ "authority": vault.to_string(), "scope": scope.to_string(), "actions": items });
    let text = changes.run_named("scope.story.sendToLabeled", &inputs.to_string()).unwrap();

    let data = changes.setup.svm.get_account(&scope).unwrap().data;
    let restrictions = Scope::parse(&data).unwrap().entries.iter().filter(|entry| !entry.allows()).count();
    assert_eq!(restrictions, sends.len());
    println!("MEASURE sendToLabeled of six sends: {} text bytes, {} CU", text.len(), changes.last_units);
}

/// An item names its action and the input that the restriction limits. One without that input is
/// refused, and the scope keeps its rules.
#[test]
fn an_item_without_the_limited_input_is_refused() {
    let (mut changes, scope, vault) = changes_for(story_definitions!("sendToLabeled"));
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}","actions":["solana.org/token.transfer@^1"]}}"#);
    let refused = changes.run_named("scope.story.sendToLabeled", &inputs).unwrap_err();

    assert!(refused.to_string().contains("missingEntryWord"), "{refused}");
    assert_eq!(changes.stored(&scope).unwrap().rules, ["org:solana.foundation"]);
}
