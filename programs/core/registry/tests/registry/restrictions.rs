//! Restrictions in the scope that `execute` applies. Each restriction of a rule that names the step
//! must hold, whichever allow entry permits the step.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "the fixtures panic like the tests that call them")]

use anchor_v2_testing::Signer;
use intents_program_testing::definitions;
use registry::intent_args::AccountSlot;
use registry::{RegistryError, ScopeEntryArgs, ScopeUpdate};

use crate::client::system_program;
use crate::execute::{change_own_scope, enforce, BundleTerms, Transfer};
use crate::follows::follow;
use crate::known_recipients::{book_of, label, transfer, units};
use crate::svm::{funded, SOL};
use crate::vector::own_scope;
use crate::vector::scope_restrictions::{restriction, to_in_label_book};

const TRANSFER: &str = "interface:solana.org/token.transfer@^1";

fn contacts_only() -> ScopeEntryArgs {
    ScopeEntryArgs {
        rule: TRANSFER.into(),
        limits: vec![to_in_label_book()],
        interface: Some(AccountSlot::new(0)),
        implementation: None,
        effect: 0,
    }
}

fn deny(rule: &str) -> ScopeEntryArgs {
    restriction(ScopeEntryArgs {
        rule: rule.into(),
        limits: Vec::new(),
        interface: None,
        implementation: None,
        effect: 0,
    })
}

/// The own scope of `from` allows every action of solana.org and binds.
fn allowed_transfer() -> Transfer {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    enforce(&mut setup.svm, &setup.from).unwrap();

    setup
}

fn restrict(setup: &mut Transfer, entries: Vec<ScopeEntryArgs>) {
    let interface = setup.published.accounts.interface_version;
    let from = setup.from.insecure_clone();

    change_own_scope(&mut setup.svm, &from, ScopeUpdate::Widen(entries), &[interface]).unwrap();
}

#[test]
fn a_send_passes_a_restriction_that_holds_and_fails_one_that_does_not() {
    let mut setup = allowed_transfer();
    restrict(&mut setup, vec![restriction(contacts_only())]);
    let book = book_of(&setup.from.pubkey());

    let stranger = transfer(&mut setup, Some(book)).unwrap_err();
    assert!(stranger.is(RegistryError::OutOfScope), "{stranger}");

    let from = setup.from.insecure_clone();
    let to = setup.to.pubkey();
    label(&mut setup, &from, &to, "Bob");
    transfer(&mut setup, Some(book)).unwrap();

    let unhinted = transfer(&mut setup, None).unwrap_err();
    assert!(unhinted.is(RegistryError::OutOfScope), "{unhinted}");
}

/// The rule of the implementation that the send runs, at its exact version.
fn transfer_provider() -> String {
    let document: serde_json::Value = serde_json::from_str(definitions::SYSTEM_TRANSFER).unwrap();

    format!("impl:{}@{}", document["id"].as_str().unwrap(), document["version"].as_str().unwrap())
}

#[test]
fn a_deny_refuses_a_send_that_the_organization_rule_allows() {
    for rule in [TRANSFER.to_owned(), transfer_provider(), "org:solana.org".to_owned()] {
        let mut setup = allowed_transfer();
        transfer(&mut setup, None).unwrap();

        restrict(&mut setup, vec![deny(&rule)]);
        let denied = transfer(&mut setup, None).unwrap_err();
        assert!(denied.is(RegistryError::OutOfScope), "{rule}: {denied}");
    }
}

#[test]
fn a_restriction_of_another_action_or_provider_does_not_touch_the_send() {
    let mut setup = allowed_transfer();
    restrict(
        &mut setup,
        vec![
            deny("interface:solana.org/token.swap@^1"),
            deny("interface:solana.org/token.transfer@^2"),
            deny("impl:solana.org/system.token.transfer@99.0.0"),
            deny("org:chewing.glass"),
        ],
    );

    transfer(&mut setup, None).unwrap();
}

/// A restriction permits nothing, so a scope of restrictions alone refuses every step.
#[test]
fn a_restriction_that_holds_does_not_permit_the_send() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    own_scope::set_defaults(&mut setup.svm, &["org:chewing.glass"]).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    enforce(&mut setup.svm, &setup.from).unwrap();
    restrict(&mut setup, vec![restriction(contacts_only())]);
    let from = setup.from.insecure_clone();
    let to = setup.to.pubkey();
    label(&mut setup, &from, &to, "Bob");

    let refused = transfer(&mut setup, Some(book_of(&from.pubkey()))).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");
}

/// The follower's own scope binds and has no restriction. The followed scope's restriction holds
/// for the follower too.
#[test]
fn a_follower_obeys_the_restriction_of_the_followed_scope() {
    let mut setup = allowed_transfer();
    let leader = funded(&mut setup.svm, SOL).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &leader.pubkey()).unwrap();
    let interface = setup.published.accounts.interface_version;
    let widen = ScopeUpdate::Widen(vec![deny(TRANSFER)]);
    change_own_scope(&mut setup.svm, &leader, widen, &[interface]).unwrap();
    let leader_scope = own_scope::address(&leader.pubkey());
    transfer(&mut setup, None).unwrap();

    follow(&mut setup.svm, &setup.from.pubkey(), &leader_scope);
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let readonly = intents_planner::AccountMeta {
        address: crate::intents::spec_address(&leader_scope),
        role: intents_spec::AccountRole::Readonly,
    };
    let terms = BundleTerms { accounts: vec![readonly], ..BundleTerms::default() };
    let bundle = setup.bundle_with(&[step], &terms).unwrap();
    let refused = setup.send(&bundle).unwrap_err();

    assert!(refused.is(RegistryError::OutOfScope), "{refused}");
}

/// The cost of a send under `org:solana.org` alone, and with six restrictions: the contacts limit
/// of the send's interface and the denies of five other actions.
#[test]
fn measure_a_send_under_six_restrictions() {
    let mut setup = allowed_transfer();
    let book = book_of(&setup.from.pubkey());
    let from = setup.from.insecure_clone();
    let to = setup.to.pubkey();
    label(&mut setup, &from, &to, "Bob");
    let alone = units(&mut setup, book);

    let others = ["token.mint", "token.netPayment", "token.payment", "token.paymentAll", "token.transferAll"];
    let rules = others.map(|name| format!("interface:solana.org/{name}@^1"));
    let mut allowing = allowed_transfer();
    let (owner, recipient) = (allowing.from.insecure_clone(), allowing.to.pubkey());
    label(&mut allowing, &owner, &recipient, "Bob");
    restrict(&mut allowing, rules.iter().map(|rule| ScopeEntryArgs { effect: 0, ..deny(rule) }).collect());
    let five_allows = units(&mut allowing, book_of(&owner.pubkey()));

    restrict(&mut setup, rules.iter().map(|rule| deny(rule)).collect());
    let five_others = units(&mut setup, book);

    restrict(&mut setup, vec![restriction(contacts_only())]);
    let six = units(&mut setup, book);

    println!(
        "MEASURE restrictions: {alone} CU under org:solana.org alone, {five_allows} CU with five allow entries of \
         other actions, {five_others} CU with five restrictions of other actions, {six} CU with the contacts limit \
         of the send as a sixth"
    );
}
