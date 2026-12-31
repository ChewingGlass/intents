//! A restriction under the lock and the loosening delay. An added restriction tightens, so it applies
//! at once and a narrow-only scope takes it. A removed restriction loosens, so it waits for the delay
//! and a narrow-only scope refuses it.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "the fixtures panic like the tests that call them"
)]

use intents_spec::registry::labels::BookLimit;
use intents_spec::registry::scope::{EntryEffect, Scope, ScopeEntry, ScopeLock, ScopeOp};
use intents_spec::BaseType;
use registry::{
    EntryName, NarrowScopeArgs, RegistryError, ScopeEntryArgs, ScopeLimitArgs, ScopeReplacement, ScopeUpdate,
};

use super::scope::entry;
use super::scope_delay::{Delayed, DELAY_SECONDS};

const TRANSFER: &str = "interface:solana.org/token.transfer@^1";

/// `entry` as a restriction.
pub(crate) fn restriction(entry: ScopeEntryArgs) -> ScopeEntryArgs {
    ScopeEntryArgs { effect: EntryEffect::Restrict.code(), ..entry }
}

pub(crate) fn to_in_label_book() -> ScopeLimitArgs {
    to_in_label_book_as("wallet")
}

fn to_in_label_book_as(kind: &str) -> ScopeLimitArgs {
    ScopeLimitArgs {
        input: solana_sha256_hasher::hash(b"to").to_bytes(),
        value: BookLimit(kind).value().unwrap(),
        operator: ScopeOp::InLabelBook.into(),
        value_type: [BaseType::Address.into(), 0],
    }
}

fn contacts_only() -> ScopeEntryArgs {
    restriction(entry(TRANSFER, vec![to_in_label_book()]))
}

fn entries(delayed: &Delayed) -> Vec<ScopeEntry> {
    let data = delayed.setup.svm.get_account(&delayed.scope.key).unwrap().data;

    Scope::parse(&data).unwrap().entries.to_vec()
}

fn restriction_hashes(delayed: &Delayed) -> Vec<EntryName> {
    entries(delayed).iter().filter(|entry| !entry.allows()).map(EntryName::of).collect()
}

fn remove_restrictions(delayed: &Delayed) -> ScopeUpdate {
    ScopeUpdate::Narrow(NarrowScopeArgs { remove: restriction_hashes(delayed), replace: Vec::new() })
}

#[test]
fn an_added_restriction_applies_at_once_and_its_removal_waits_for_the_delay() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(ScopeUpdate::Widen(vec![contacts_only()])).unwrap();
    assert_eq!(restriction_hashes(&delayed).len(), 1);
    assert!(!delayed.pending());

    let removal = remove_restrictions(&delayed);
    delayed.change(removal).unwrap();
    assert!(delayed.pending());
    assert_eq!(restriction_hashes(&delayed).len(), 1);

    delayed.advance(DELAY_SECONDS - 1);
    let early = delayed.change(remove_restrictions(&delayed)).unwrap_err();
    assert!(early.is(RegistryError::ScopeChangeNotReady), "{early}");

    delayed.cancel().unwrap();
    assert!(!delayed.pending());
    delayed.change(remove_restrictions(&delayed)).unwrap();
    assert_eq!(restriction_hashes(&delayed).len(), 1);

    delayed.advance(DELAY_SECONDS);
    delayed.change(remove_restrictions(&delayed)).unwrap();
    assert!(restriction_hashes(&delayed).is_empty());
    assert_eq!(entries(&delayed).len(), 1);
}

#[test]
fn a_narrow_only_scope_takes_a_restriction_and_keeps_it() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(ScopeUpdate::SetLock(ScopeLock::NarrowOnly.code())).unwrap();
    delayed.change(ScopeUpdate::Widen(vec![contacts_only(), restriction(entry("org:ore.com", vec![]))])).unwrap();
    assert_eq!(restriction_hashes(&delayed).len(), 2);

    let removed = delayed.change(remove_restrictions(&delayed)).unwrap_err();
    assert!(removed.is(RegistryError::ScopeLocked), "{removed}");

    let mixed = ScopeUpdate::Widen(vec![restriction(entry("org:chewing.glass", vec![])), entry("org:ore.com", vec![])]);
    let refused = delayed.change(mixed).unwrap_err();
    assert!(refused.is(RegistryError::ScopeLocked), "{refused}");
    assert_eq!(restriction_hashes(&delayed).len(), 2);
}

#[test]
fn a_frozen_scope_refuses_a_restriction() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(ScopeUpdate::SetLock(ScopeLock::Frozen.code())).unwrap();
    let refused = delayed.change(ScopeUpdate::Widen(vec![contacts_only()])).unwrap_err();

    assert!(refused.is(RegistryError::ScopeLocked), "{refused}");
    assert!(restriction_hashes(&delayed).is_empty());
}

/// A replacement takes the place of an allow entry only, so a restriction changes by an addition
/// and a removal. The same restriction twice is refused.
#[test]
fn a_restriction_is_not_replaced_or_added_twice() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(ScopeUpdate::Widen(vec![contacts_only()])).unwrap();
    let [named] = restriction_hashes(&delayed)[..] else { panic!("one restriction") };
    let deny = restriction(entry(TRANSFER, vec![]));
    let replace = vec![ScopeReplacement { entry: named, new_entry: deny }];
    let replaced = delayed.change(ScopeUpdate::Narrow(NarrowScopeArgs { remove: Vec::new(), replace })).unwrap_err();
    assert!(replaced.is(RegistryError::ScopeLocked), "{replaced}");

    let twice = delayed.change(ScopeUpdate::Widen(vec![contacts_only()])).unwrap_err();
    assert!(twice.is(RegistryError::InvalidScope), "{twice}");
}

/// The allow entry and the restriction of one rule are two entries. A removal of the allow entry
/// tightens, so it applies at once, and the restriction stays.
#[test]
fn an_allow_entry_and_a_restriction_of_one_rule_change_apart() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(ScopeUpdate::Widen(vec![contacts_only()])).unwrap();
    let allowed: Vec<EntryName> = entries(&delayed).iter().filter(|entry| entry.allows()).map(EntryName::of).collect();

    delayed.change(ScopeUpdate::Narrow(NarrowScopeArgs { remove: allowed, replace: Vec::new() })).unwrap();
    assert!(!delayed.pending());
    let kept = entries(&delayed);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].effect(), Ok(EntryEffect::Restrict));
    assert_eq!(kept[0].rule(), Ok(TRANSFER));
}

/// A limit of another kind admits other entries, so a replacement of an allow entry's `as wallet`
/// by another kind loosens, and a narrow-only scope refuses it.
#[test]
fn a_narrow_only_scope_refuses_a_replacement_by_another_kind() {
    let mut delayed = Delayed::new().unwrap();
    let allow = |kind: &str| entry(TRANSFER, vec![to_in_label_book_as(kind)]);
    delayed.change(ScopeUpdate::Widen(vec![allow("wallet")])).unwrap();
    delayed.advance(DELAY_SECONDS);
    delayed.change(ScopeUpdate::Widen(vec![allow("wallet")])).unwrap();
    delayed.change(ScopeUpdate::SetLock(ScopeLock::NarrowOnly.code())).unwrap();
    let held = entries(&delayed);
    let named = held.iter().find(|entry| entry.allows() && entry.rule() == Ok(TRANSFER)).map(EntryName::of).unwrap();

    let replace = vec![ScopeReplacement { entry: named, new_entry: allow("multisig") }];
    let refused = delayed.change(ScopeUpdate::Narrow(NarrowScopeArgs { remove: Vec::new(), replace })).unwrap_err();
    assert!(refused.is(RegistryError::ScopeLocked), "{refused}");
}

/// A restriction that names no input of its interface is refused when it is added.
#[test]
fn a_restriction_on_an_input_that_the_interface_lacks_is_refused() {
    let mut delayed = Delayed::new().unwrap();
    let missing = ScopeLimitArgs { input: solana_sha256_hasher::hash(b"recipient").to_bytes(), ..to_in_label_book() };
    let refused = delayed.change(ScopeUpdate::Widen(vec![restriction(entry(TRANSFER, vec![missing]))])).unwrap_err();

    assert!(refused.is(RegistryError::InvalidScopeLimit), "{refused}");
}

/// A widening with no entry loosens, so it waits for the delay and a narrow-only scope refuses it.
#[test]
fn an_empty_widening_loosens() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(ScopeUpdate::Widen(Vec::new())).unwrap();
    assert!(delayed.pending());

    delayed.change(ScopeUpdate::SetLock(ScopeLock::NarrowOnly.code())).unwrap();
    let refused = delayed.change(ScopeUpdate::Widen(Vec::new())).unwrap_err();
    assert!(refused.is(RegistryError::ScopeLocked), "{refused}");
}

/// A widening that adds an allow entry waits whole, so its restriction does not apply early either.
#[test]
fn a_widening_of_an_allow_entry_and_a_restriction_waits_whole() {
    let mut delayed = Delayed::new().unwrap();
    let mixed = || ScopeUpdate::Widen(vec![entry("org:ore.com", vec![]), contacts_only()]);
    delayed.change(mixed()).unwrap();

    assert!(delayed.pending());
    assert!(restriction_hashes(&delayed).is_empty());
    assert_eq!(entries(&delayed).len(), 1);

    delayed.advance(DELAY_SECONDS);
    delayed.change(mixed()).unwrap();
    assert_eq!(entries(&delayed).len(), 3);
}

/// A narrowing that removes a restriction loosens, even with an allow entry beside it.
#[test]
fn a_narrowing_of_an_allow_entry_and_a_restriction_loosens() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(ScopeUpdate::Widen(vec![contacts_only()])).unwrap();
    let every: Vec<EntryName> = entries(&delayed).iter().map(EntryName::of).collect();
    let both = || ScopeUpdate::Narrow(NarrowScopeArgs { remove: every.clone(), replace: Vec::new() });

    delayed.change(both()).unwrap();
    assert!(delayed.pending());
    assert_eq!(entries(&delayed).len(), 2);

    delayed.cancel().unwrap();
    delayed.change(ScopeUpdate::SetLock(ScopeLock::NarrowOnly.code())).unwrap();
    let refused = delayed.change(both()).unwrap_err();
    assert!(refused.is(RegistryError::ScopeLocked), "{refused}");
    assert_eq!(entries(&delayed).len(), 2);
}

#[test]
fn an_effect_that_names_no_effect_is_refused() {
    let mut delayed = Delayed::new().unwrap();
    let unknown = ScopeEntryArgs { effect: 2, ..entry("org:ore.com", vec![]) };
    let refused = delayed.change(ScopeUpdate::Widen(vec![unknown])).unwrap_err();

    assert!(refused.is(RegistryError::InvalidScope), "{refused}");
}
