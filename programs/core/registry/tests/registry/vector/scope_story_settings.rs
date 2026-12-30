//! The stories that state the rules a scope keeps, its lock, or that it follows no scope:
//! `scope.story.onlyPublisher` and `scope.story.onlyActions` build `AllowOnlyScopeEntries`, and
//! `freeze`, `allowLessOnly` and `stopFollowing` fix the value of an existing change. Each run checks
//! that the signed text fits the ledger's budget.
#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use intents_spec::registry::scope::ScopeLock;
use intents_spec::wire::{Checked, PodU16};

use super::scope_changes::{rule_entry, ScopeChanges};
use super::*;

const TRANSFER: &str = "interface:solana.org/token.transfer@^1";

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

fn changes_with(definitions: (&'static str, &'static str), rules: &[&str]) -> (ScopeChanges, Address, Address) {
    let mut changes = ScopeChanges::new(definitions).unwrap();
    let scope = changes.payer_scope(rules.iter().map(|rule| rule_entry(rule)).collect()).unwrap();
    let vault = changes.vault();

    (changes, scope, vault)
}

fn only_publisher(
    changes: &mut ScopeChanges,
    scope: &Address,
    vault: &Address,
    organization: &str,
) -> Result<String, Failure> {
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}","organizations":["{organization}"]}}"#);
    changes.run_named("scope.story.onlyPublisher", &inputs)
}

fn sorted(mut rules: Vec<String>) -> Vec<String> {
    rules.sort_unstable();
    rules
}

#[test]
fn only_publisher_keeps_its_rule_and_names_the_rules_that_go() {
    let rules = ["org:solana.foundation", "org:solana.org", TRANSFER];
    let (mut changes, scope, vault) = changes_with(story_definitions!("onlyPublisher"), &rules);
    let text = only_publisher(&mut changes, &scope, &vault, "solana.org").unwrap();

    assert!(text.contains("allow only what solana.org publishes"), "{text}");
    assert!(text.contains(&format!(r#"remove "org:solana.foundation, {TRANSFER}""#)), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().rules, ["org:solana.org"]);

    let again = only_publisher(&mut changes, &scope, &vault, "solana.org").unwrap_err();
    assert!(again.to_string().contains("allowsOnlyThese"), "{again}");
}

#[test]
fn only_publisher_adds_the_rule_that_the_scope_lacks() {
    let (mut changes, scope, vault) = changes_with(story_definitions!("onlyPublisher"), &["org:solana.foundation"]);
    only_publisher(&mut changes, &scope, &vault, "solana.org").unwrap();

    assert_eq!(changes.stored(&scope).unwrap().rules, ["org:solana.org"]);
}

#[test]
fn only_actions_keeps_each_listed_action() {
    let rules = ["org:solana.foundation", TRANSFER];
    let (mut changes, scope, vault) = changes_with(story_definitions!("onlyActions"), &rules);
    let inputs = format!(
        r#"{{"authority":"{vault}","scope":"{scope}","actions":["solana.org/token.transfer@^1","solana.org/token.payment@^1"]}}"#
    );
    let text = changes.run_named("scope.story.onlyActions", &inputs).unwrap();

    assert!(text.contains(r#"remove "org:solana.foundation""#), "{text}");
    let kept = sorted(changes.stored(&scope).unwrap().rules);
    assert_eq!(kept, ["interface:solana.org/token.payment@^1", TRANSFER]);
}

#[test]
fn a_value_that_adds_a_limit_is_refused() {
    let (mut changes, scope, vault) = changes_with(story_definitions!("onlyPublisher"), &["org:solana.foundation"]);
    let refused = only_publisher(&mut changes, &scope, &vault, "solana.org where amount <= 1").unwrap_err();

    assert!(refused.to_string().contains("badEntryValue"), "{refused}");
    assert_eq!(changes.stored(&scope).unwrap().rules, ["org:solana.foundation"]);
}

/// A removal tightens, so it applies at once under a delay and a narrow-only lock. A rule that the
/// scope lacks loosens, so the lock refuses the whole text.
#[test]
fn removals_apply_at_once_and_the_lock_refuses_an_added_rule() {
    let rules = ["org:solana.foundation", "org:solana.org"];
    let (mut changes, scope, vault) = changes_with(story_definitions!("onlyPublisher"), &rules);
    changes.edit_header(&scope, |header| header.loosen_delay_hours = PodU16::new(24)).unwrap();
    changes.edit_header(&scope, |header| header.lock = Checked::new(ScopeLock::NarrowOnly)).unwrap();
    only_publisher(&mut changes, &scope, &vault, "solana.org").unwrap();
    assert_eq!(changes.stored(&scope).unwrap().rules, ["org:solana.org"]);

    changes.edit_header(&scope, |header| header.loosen_delay_hours = PodU16::new(0)).unwrap();
    let locked = only_publisher(&mut changes, &scope, &vault, "solana.foundation").unwrap_err();
    assert!(locked.is(registry::RegistryError::ScopeLocked), "{locked}");
    assert_eq!(changes.stored(&scope).unwrap().rules, ["org:solana.org"]);
}

/// Under a delay an added rule would wait while the removals apply at once, so the builder refuses.
#[test]
fn under_a_delay_a_rule_that_the_scope_lacks_is_refused() {
    let rules = ["org:solana.foundation", TRANSFER];
    let (mut changes, scope, vault) = changes_with(story_definitions!("onlyPublisher"), &rules);
    changes.edit_header(&scope, |header| header.loosen_delay_hours = PodU16::new(24)).unwrap();
    let refused = only_publisher(&mut changes, &scope, &vault, "solana.org").unwrap_err();

    assert!(refused.to_string().contains("delayedAllowOnly"), "{refused}");
    assert_eq!(changes.stored(&scope).unwrap().rules, rules);
}

/// The cost of a story that keeps one rule against `scope.narrow` of the same rules.
#[test]
fn measure_only_publisher() {
    let rules = ["org:solana.foundation", "org:solana.org", TRANSFER];
    let (mut changes, scope, vault) = changes_with(story_definitions!("onlyPublisher"), &rules);
    only_publisher(&mut changes, &scope, &vault, "solana.org").unwrap();

    println!("MEASURE scope story onlyPublisher removing 2 rules: {} CU", changes.last_units);
}

#[test]
fn freeze_and_allow_less_only_set_the_lock() {
    let (mut changes, scope, vault) = changes_with(story_definitions!("allowLessOnly"), &["org:solana.org"]);
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}"}}"#);
    let text = changes.run_named("scope.story.allowLessOnly", &inputs).unwrap();
    assert!(text.contains("to narrowOnly") && text.contains("in place of editable"), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().header.lock(), Ok(ScopeLock::NarrowOnly));

    let (mut changes, scope, vault) = changes_with(story_definitions!("freeze"), &["org:solana.org"]);
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}"}}"#);
    let text = changes.run_named("scope.story.freeze", &inputs).unwrap();
    assert!(text.contains(&format!("freeze scope {scope}")) && text.contains("this cannot be undone"), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().header.lock(), Ok(ScopeLock::Frozen));
}

#[test]
fn stop_following_clears_the_followed_scope() {
    let (mut changes, scope, vault) = changes_with(story_definitions!("stopFollowing"), &["org:solana.org"]);
    let followed = Address::new_unique();
    let account = changes.setup.svm.get_account(&scope).unwrap();
    changes.setup.svm.set_account(followed, account).unwrap();
    changes.edit_header(&scope, |header| header.follows = intents_spec::Address(followed.to_bytes())).unwrap();
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}"}}"#);
    let text = changes.run_named("scope.story.stopFollowing", &inputs).unwrap();

    assert!(text.contains(&format!("follow no scope as \"my vault\", in place of {followed}")), "{text}");
    assert_eq!(changes.stored(&scope).unwrap().header.follows(), None);
}
