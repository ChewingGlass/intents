//! How many entries a scope holds before a path that reads or writes it fails.
#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use intents_spec::registry::scope::{Scope, MAX_NEW_SCOPE_ENTRIES, MAX_SCOPE_ENTRIES};
use registry::{EntryName, NarrowScopeArgs, RegistryError, ScopeReplacement, ScopeUpdate};

use super::scope::{capped, entry, install, Scopes};
use super::*;
use crate::cost::{instructions_cost, Cost};

/// A 216-byte rule, the longest that a scope entry holds, whose key differs for each `at`.
fn longest_rule(at: usize) -> String {
    format!("impl:o{at:05}{}/{}@65535.65535.65535", "o".repeat(58), "n".repeat(128))
}

fn widen(at: usize) -> ScopeUpdate {
    ScopeUpdate::Widen(vec![entry(&longest_rule(at), vec![])])
}

fn outcome(sent: Result<TransactionMetadata, Failure>) -> String {
    match sent {
        Ok(sent) => format!("{} CU", sent.compute_units_consumed),
        Err(failed) => format!("fails: {}", failed.error),
    }
}

/// A scope of `held` entries, an allow of solana.org and a cap of SOL among them, and a wallet that follows it.
fn scope_of(held: usize) -> (Setup, Scopes) {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let scope = Scopes::new();
    scope.create(&mut setup, vec![entry("org:solana.org", vec![]), capped(SOL)], 300).unwrap();
    install(&mut setup, crate::svm::keypair(), scope.key).unwrap();
    setup.svm.airdrop(&scope.admin.pubkey(), SOL.saturating_mul(u64::try_from(held).unwrap())).unwrap();
    for at in 2..held {
        scope.change(&mut setup, widen(at), &scope.admin).unwrap();
    }

    (setup, scope)
}

fn capped_name(setup: &Setup, scope: &Scopes) -> EntryName {
    let account = setup.svm.get_account(&scope.key).unwrap();
    let stored = Scope::parse(&account.data).unwrap();
    let entry =
        stored.entries.iter().find(|entry| entry.rule() == Ok("interface:solana.org/token.transfer@^1")).unwrap();

    EntryName::of(entry)
}

/// Runs a SOL send of the wallet that follows the scope, a narrowing by one replacement, and a
/// widening by one entry, plain and under a delay, on a scope of `held` entries.
fn every_path(held: usize) -> [Result<TransactionMetadata, Failure>; 5] {
    let (mut setup, scope) = scope_of(held);
    let plan = setup.plan("system.token.transfer", setup.wallet.system_address(), Address::default(), 1).unwrap();
    let instructions = setup.signed(&plan, None).unwrap();
    let execute = send(&mut setup.svm, &instructions, &[&setup.payer]);

    let replace = ScopeReplacement { entry: capped_name(&setup, &scope), new_entry: capped(SOL - 1) };
    let narrow = ScopeUpdate::Narrow(NarrowScopeArgs { remove: vec![], replace: vec![replace] });
    let narrowed = scope.change(&mut setup, narrow, &scope.admin);
    let widened = scope.change(&mut setup, widen(held), &scope.admin);

    let (mut setup, scope) = scope_of(held);
    scope.change(&mut setup, ScopeUpdate::SetLoosenDelay(1), &scope.admin).unwrap();
    let first = scope.change(&mut setup, widen(held), &scope.admin);
    let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
    clock.unix_timestamp = clock.unix_timestamp.saturating_add(3_600);
    setup.svm.set_sysvar(&clock);
    let second = scope.change(&mut setup, widen(held), &scope.admin);

    [execute, narrowed, widened, first, second]
}

/// A scope of 48 entries takes one more on every path.
#[test]
fn a_scope_of_48_entries_takes_one_more_on_every_path() {
    for sent in every_path(48) {
        sent.unwrap();
    }
}

/// A scope one entry short of `MAX_SCOPE_ENTRIES` takes its last entry on every path, and a full
/// scope refuses one more with a named error.
#[test]
fn a_scope_fills_to_the_most_entries_and_refuses_one_more() {
    for sent in every_path(MAX_SCOPE_ENTRIES - 1) {
        sent.unwrap();
    }

    let [execute, narrowed, widened, first, _] = every_path(MAX_SCOPE_ENTRIES);
    execute.unwrap();
    narrowed.unwrap();
    for refused in [widened, first] {
        let refused = refused.unwrap_err();
        assert!(refused.is(RegistryError::TooManyScopeEntries), "{refused}");
    }
}

/// One instruction grows a new account by at most 10,240 bytes, so a create of more entries is refused.
#[test]
fn a_new_scope_holds_at_most_the_entries_that_one_instruction_creates() {
    let rules: Vec<String> = (0..=MAX_NEW_SCOPE_ENTRIES).map(|at| format!("org:org{at}")).collect();
    let entries = |count: usize| rules.iter().take(count).map(|rule| entry(rule, vec![])).collect();

    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let refused = Scopes::new().create(&mut setup, entries(MAX_NEW_SCOPE_ENTRIES + 1), 300).unwrap_err();
    assert!(refused.is(RegistryError::TooManyScopeEntries), "{refused}");
    Scopes::new().create(&mut setup, entries(MAX_NEW_SCOPE_ENTRIES), 300).unwrap();
}

#[test]
fn measure_every_scope_path_by_the_number_of_entries() {
    for held in [48, 128, MAX_SCOPE_ENTRIES - 1] {
        let [execute, narrowed, widened, first, second] = every_path(held).map(outcome);

        println!(
            "MEASURE scope of {held}: execute {execute}; narrow by one replacement {narrowed}; widen by one {widened}; delayed widen {first}, then {second}"
        );
    }
}

#[test]
fn measure_removing_ten_entries_of_a_scope() {
    for held in [48, MAX_SCOPE_ENTRIES] {
        let (mut setup, scope) = scope_of(held);
        let account = setup.svm.get_account(&scope.key).unwrap();
        let stored = Scope::parse(&account.data).unwrap();
        let names: Vec<EntryName> = stored
            .entries
            .iter()
            .filter(|entry| entry.rule().is_ok_and(|rule| rule.starts_with("impl:")))
            .step_by(4)
            .take(10)
            .map(EntryName::of)
            .collect();
        let narrow = ScopeUpdate::Narrow(NarrowScopeArgs { remove: names, replace: vec![] });

        println!("MEASURE remove 10 of {held}: {}", outcome(scope.change(&mut setup, narrow, &scope.admin)));
    }
}

/// One instruction grows an account by at most 10,240 bytes, so a widening of more than 19 entries
/// is refused before any delay, also under one.
#[test]
fn a_widening_of_more_entries_than_one_instruction_grows_is_refused() {
    let twenty = || ScopeUpdate::Widen((0..20).map(|at| entry(&format!("org:o{at}"), vec![])).collect());

    let (mut setup, scope) = scope_of(2);
    let refused = scope.change(&mut setup, twenty(), &scope.admin).unwrap_err();
    assert!(refused.is(RegistryError::TooManyAddedScopeEntries), "{refused}");

    scope.change(&mut setup, ScopeUpdate::SetLoosenDelay(1), &scope.admin).unwrap();
    let refused = scope.change(&mut setup, twenty(), &scope.admin).unwrap_err();
    assert!(refused.is(RegistryError::TooManyAddedScopeEntries), "{refused}");

    let nineteen = ScopeUpdate::Widen((0..19).map(|at| entry(&format!("org:o{at}"), vec![])).collect());
    scope.change(&mut setup, nineteen, &scope.admin).unwrap();
}

/// A loosening waits under the delay. When a tightening fills the scope in the wait, the second
/// run of the loosening is refused.
#[test]
fn a_waiting_widening_is_refused_when_the_scope_filled_in_the_wait() {
    let (mut setup, scope) = scope_of(MAX_SCOPE_ENTRIES - 1);
    scope.change(&mut setup, ScopeUpdate::SetLoosenDelay(1), &scope.admin).unwrap();
    scope.change(&mut setup, widen(MAX_SCOPE_ENTRIES), &scope.admin).unwrap();

    let deny = super::scope_restrictions::restriction(entry("org:filler.org", vec![]));
    scope.change(&mut setup, ScopeUpdate::Widen(vec![deny]), &scope.admin).unwrap();
    let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
    clock.unix_timestamp = clock.unix_timestamp.saturating_add(3_600);
    setup.svm.set_sysvar(&clock);

    let refused = scope.change(&mut setup, widen(MAX_SCOPE_ENTRIES), &scope.admin).unwrap_err();
    assert!(refused.is(RegistryError::TooManyScopeEntries), "{refused}");
}

/// What a send by a wallet that follows a scope of `held` entries costs, what a narrowing of the scope
/// by one replacement costs, and what a widening of the scope by one entry costs.
pub(crate) struct ScopeCosts {
    pub(crate) send: Cost,
    pub(crate) narrow: Cost,
    pub(crate) widen: Cost,
}

pub(crate) fn pinned_costs(held: usize) -> Result<ScopeCosts, Failure> {
    let (setup, scope) = scope_of(held);
    let plan = setup.plan("system.token.transfer", setup.wallet.system_address(), Address::default(), 1)?;
    let send = setup.cost_of(&plan)?;

    let replace = ScopeReplacement { entry: capped_name(&setup, &scope), new_entry: capped(SOL - 1) };
    let narrowing = ScopeUpdate::Narrow(NarrowScopeArgs { remove: vec![], replace: vec![replace] });
    let narrowing = scope.change_instruction(&setup, narrowing, &scope.admin);
    let narrow = instructions_cost(&setup.svm, &[narrowing], &[&scope.admin])?;

    let widening = scope.change_instruction(&setup, widen(held), &scope.admin);
    let widen = instructions_cost(&setup.svm, &[widening], &[&scope.admin])?;

    Ok(ScopeCosts { send, narrow, widen })
}
