//! Random widenings and narrowings of a scope under a loosening delay, against a reference that
//! copies the entries, edits the copy and sorts it.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the property test panics on the first difference"
)]

use intents_spec::registry::scope::{Scope, ScopeEntry, ScopeOp};
use proptest::prelude::*;
use registry::{EntryName, NarrowScopeArgs, ScopeEntryArgs, ScopeReplacement, ScopeUpdate};

use super::scope::{capped, entry, Scopes};
use super::scope_restrictions::restriction;
use super::*;

const CAPS: [u64; 5] = [256, 512, 768, 1024, 1280];

/// Allow and deny entries of four organizations, and allow and limit entries of one interface with
/// each cap: 18 entries, as many as one create holds.
fn universe() -> Vec<ScopeEntryArgs> {
    let organizations = ["org:a.org", "org:b.org", "org:c.org", "org:d.org"];
    let organizations = organizations.iter().flat_map(|rule| [entry(rule, vec![]), restriction(entry(rule, vec![]))]);
    let caps = CAPS.iter().flat_map(|cap| [capped(*cap), restriction(capped(*cap))]);

    organizations.chain(caps).collect()
}

/// The arguments of `universe` in the same order as the entries that a create compiles from them.
fn compiled(setup: &mut Setup, scope: &Scopes) -> Vec<ScopeEntry> {
    let arguments = universe();
    scope.create(setup, universe(), 300).unwrap();
    let stored = stored(setup, scope);
    let of = |argument: &ScopeEntryArgs| {
        let cap =
            argument.limits.iter().find(|limit| limit.operator == u8::from(ScopeOp::AtMost)).map(|limit| limit.value);
        let same = |entry: &&ScopeEntry| {
            let stored_cap =
                entry.limits().unwrap().iter().find(|limit| limit.op() == Ok(ScopeOp::AtMost)).map(|limit| limit.value);
            entry.rule() == Ok(argument.rule.as_str())
                && u8::from(entry.effect().unwrap()) == argument.effect
                && stored_cap == cap
        };

        *stored.iter().find(same).unwrap()
    };

    arguments.iter().map(of).collect()
}

fn stored(setup: &Setup, scope: &Scopes) -> Vec<ScopeEntry> {
    Scope::parse(&setup.svm.get_account(&scope.key).unwrap().data).unwrap().entries.to_vec()
}

/// One change: the universe entries that a widening adds, or the held entries that a narrowing
/// removes and the allow entry with a cap that it replaces by a cap no higher.
#[derive(Clone, Debug)]
enum Change {
    Widen(Vec<usize>),
    Narrow { remove: Vec<usize>, replace: Option<(usize, usize)> },
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        proptest::collection::vec(0usize..18, 0..3).prop_map(Change::Widen),
        (proptest::collection::vec(0usize..32, 0..3), proptest::option::of((0usize..32, 0usize..5)))
            .prop_map(|(remove, replace)| Change::Narrow { remove, replace }),
    ]
}

/// What the reference expects of a change: the entries that it leaves, and whether it loosens. A
/// change that the registry refuses is `None`.
struct Expected {
    entries: Vec<ScopeEntry>,
    loosens: bool,
}

fn sorted(mut entries: Vec<ScopeEntry>) -> Option<Vec<ScopeEntry>> {
    entries.sort_by(ScopeEntry::compare);
    entries.windows(2).all(|pair| pair[0].compare(&pair[1]).is_lt()).then_some(entries)
}

/// The cap of an allow entry of the interface, as its index in `CAPS`.
fn cap_of(entry: &ScopeEntry) -> Option<usize> {
    let limit = entry.limits().ok()?.iter().find(|limit| limit.op() == Ok(ScopeOp::AtMost))?;

    CAPS.iter().position(|cap| limit.value[..8] == cap.to_le_bytes())
}

fn expected(held: &[ScopeEntry], universe: &[ScopeEntry], change: &Change) -> Option<Expected> {
    match change {
        Change::Widen(added) => {
            let added: Vec<ScopeEntry> = added.iter().map(|at| universe[*at]).collect();
            let loosens = added.is_empty() || added.iter().any(ScopeEntry::allows);

            sorted([held, &added].concat()).map(|entries| Expected { entries, loosens })
        }
        Change::Narrow { remove, replace } => {
            let removed: Vec<usize> = remove.iter().map(|at| at % held.len().max(1)).collect();
            let replaced = replace.map(|(at, cap)| (at % held.len().max(1), cap));
            let mut named: Vec<usize> = removed.iter().copied().chain(replaced.map(|(at, _)| at)).collect();
            named.sort_unstable();
            if held.is_empty() || named.windows(2).any(|pair| pair[0] == pair[1]) {
                return None;
            }

            let mut entries = held.to_vec();
            if let Some((at, cap)) = replaced {
                let old = cap_of(&entries[at]).filter(|_| entries[at].allows())?;
                let lower = CAPS.get(cap).copied().filter(|_| cap <= old)?;
                entries[at] = universe[8 + 2 * CAPS.iter().position(|known| *known == lower)?];
            }

            let loosens = removed.iter().any(|at| !held[*at].allows());
            let kept = entries.into_iter().enumerate().filter(|(at, _)| !removed.contains(at)).map(|(_, entry)| entry);

            sorted(kept.collect()).map(|entries| Expected { entries, loosens })
        }
    }
}

fn update(held: &[ScopeEntry], change: &Change) -> ScopeUpdate {
    let named = |at: usize| EntryName::of(&held[at % held.len().max(1)]);

    match change {
        Change::Widen(added) => ScopeUpdate::Widen(added.iter().map(|at| universe().swap_remove(*at)).collect()),
        Change::Narrow { remove, replace } => ScopeUpdate::Narrow(NarrowScopeArgs {
            remove: if held.is_empty() { Vec::new() } else { remove.iter().map(|at| named(*at)).collect() },
            replace: replace
                .filter(|_| !held.is_empty())
                .map(|(at, cap)| ScopeReplacement { entry: named(at), new_entry: capped(CAPS[cap]) })
                .into_iter()
                .collect(),
        }),
    }
}

fn pass_the_delay(setup: &mut Setup) {
    let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
    clock.unix_timestamp = clock.unix_timestamp.saturating_add(3_601);
    setup.svm.set_sysvar(&clock);
    setup.svm.expire_blockhash();
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// A tightening applies at once, and a loosening applies on its second run after the delay. The
    /// stored entries are each time the reference's, sorted, with each entry once.
    #[test]
    fn widenings_and_narrowings_match_a_copy_and_sort_reference(changes in proptest::collection::vec(change(), 1..14)) {
        let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
        let scope = Scopes::new();
        let universe = compiled(&mut setup, &scope);
        scope.change(&mut setup, ScopeUpdate::SetLoosenDelay(1), &scope.admin).unwrap();

        for change in changes {
            let held = stored(&setup, &scope);
            let update = || update(&held, &change);
            let expected = expected(&held, &universe, &change);
            let first = scope.change(&mut setup, update(), &scope.admin);

            match expected {
                None => prop_assert!(first.is_err(), "{change:?} passed"),
                Some(Expected { entries, loosens: false }) => {
                    prop_assert!(first.is_ok(), "{change:?}: {first:?}");
                    prop_assert_eq!(stored(&setup, &scope), entries);
                }
                Some(Expected { entries, loosens: true }) => {
                    prop_assert!(first.is_ok(), "{change:?}: {first:?}");
                    prop_assert_eq!(stored(&setup, &scope), held.clone(), "{:?} applied before its delay", change);
                    pass_the_delay(&mut setup);
                    let second = scope.change(&mut setup, update(), &scope.admin);
                    prop_assert!(second.is_ok(), "{change:?}: {second:?}");
                    prop_assert_eq!(stored(&setup, &scope), entries);
                }
            }
        }
    }
}
