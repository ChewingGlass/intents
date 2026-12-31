//! What a scope still lets its bunker do: pay out of its vault, add a label, and loosen its own
//! list. A limit that no intent can pass counts as a block, and so does an operator that the
//! registry does not know.

use intents_spec::registry::scope::{ScopeLock, ScopeOp};
use intents_spec::registry::scope_rule::ScopeRule;

use super::catalog::{Action, Payout, Provider};
use super::model::{HeldEntry, HeldLimit, ScopeModel};

/// The actions that let the bunker allow more again: an added entry, a removed restriction, a
/// followed scope, and a handover to a key that changes the list without the bunker's scope.
const LOOSENING_ACTIONS: [&str; 9] = [
    "solana.org/scope.widen",
    "solana.org/scope.narrow",
    "solana.org/scope.story.allowPublisher",
    "solana.org/scope.story.allowAction",
    "solana.org/scope.story.allowProvider",
    "solana.org/scope.story.onlyPublisher",
    "solana.org/scope.story.onlyActions",
    "solana.org/scope.follow",
    "solana.org/scope.setAuthority",
];

pub(super) const LABELS_ADD: &str = "solana.org/labels.add";

/// The registry's check of a rule: the publisher of the implementation, the interface at that major
/// version, or the implementation at that exact version.
fn permits(rule: &str, provider: &Provider) -> bool {
    match ScopeRule::parse(rule) {
        Ok(ScopeRule::Organization { organization }) => provider.id.organization == organization,
        Ok(ScopeRule::Interface { organization, name, major }) => {
            provider.interface.organization == organization
                && provider.interface.name == name
                && provider.interface_major == major
        }
        Ok(ScopeRule::Implementation { organization, name, version }) => {
            provider.id.organization == organization && provider.id.name == name && provider.version == version
        }
        Err(_) => false,
    }
}

/// Whether the book holds an entry that a send can use under an `in label book` value that names
/// `kind`. `recipient` says whether the limited input is the payout's recipient. The bunker can
/// also add a label.
pub(super) type LabelsUsable<'a> = &'a dyn Fn(&[u8; 32], bool) -> bool;

/// Whether some intent of `payout` passes `limit`, which is not an `in label book` limit. A zero
/// bound on the amount moves nothing.
fn passes(limit: &HeldLimit, payout: &Payout) -> bool {
    match limit.op {
        Some(ScopeOp::Equal | ScopeOp::Less | ScopeOp::AtMost) => {
            !(limit.zero && payout.amount.is_some_and(|amount| amount == limit.input))
        }
        Some(ScopeOp::Greater | ScopeOp::AtLeast | ScopeOp::InLabelBook) => true,
        None => false,
    }
}

/// The `in label book` value that one input must hold.
struct BookDemand {
    input: [u8; 32],
    kind: [u8; 32],
}

/// The demand of each input of `limits`. `None` when two limits on one input name different kinds:
/// an entry has one kind, so no address holds both.
fn book_demands<'l>(limits: impl Iterator<Item = &'l HeldLimit>) -> Option<Vec<BookDemand>> {
    let mut demands: Vec<BookDemand> = Vec::new();
    for limit in limits.filter(|limit| limit.op == Some(ScopeOp::InLabelBook)) {
        match demands.iter_mut().find(|demand| demand.input == limit.input) {
            None => demands.push(BookDemand { input: limit.input, kind: limit.book_kind }),
            Some(demand) if demand.kind == limit.book_kind => {}
            Some(_) => return None,
        }
    }

    Some(demands)
}

/// Whether some intent of `payout` passes `limits`, which every one of them checks on the same
/// address: an allow entry's limits and the limits of every restriction of the provider.
fn limits_pass(limits: &[&HeldLimit], payout: &Payout, labels_usable: LabelsUsable<'_>) -> bool {
    let Some(demands) = book_demands(limits.iter().copied()) else { return false };
    let usable = |demand: &BookDemand| labels_usable(&demand.kind, demand.input == payout.recipient);

    limits.iter().all(|limit| passes(limit, payout)) && demands.iter().all(usable)
}

/// Whether some intent of an action that pays out runs under `scope`. The registry checks every
/// restriction of the provider and then one allow entry, all on the same intent, so the limits of
/// an allow entry and of every restriction hold together.
pub(super) fn pays_out(scope: &ScopeModel, actions: &[Action], labels_usable: LabelsUsable<'_>) -> bool {
    let runs = |provider: &Provider, payout: &Payout| {
        let restrictions: Vec<&HeldEntry> =
            scope.restrictions.iter().filter(|entry| permits(&entry.rule, provider)).collect();
        if restrictions.iter().any(|entry| entry.limits.is_empty()) {
            return false;
        }

        let restricted = restrictions.iter().flat_map(|entry| entry.limits.iter());
        scope.allows.iter().filter(|entry| permits(&entry.rule, provider)).any(|allow| {
            let limits: Vec<&HeldLimit> = allow.limits.iter().chain(restricted.clone()).collect();

            limits_pass(&limits, payout, labels_usable)
        })
    };

    actions.iter().any(|action| {
        action.payout.is_some_and(|payout| action.providers.iter().any(|provider| runs(provider, &payout)))
    })
}

/// Whether `scope` runs some intent of the action `id` without a limit. A limit can refuse the intent
/// that a later change needs, so a limited action does not count.
pub(super) fn runs_freely(scope: &ScopeModel, actions: &[Action], id: &str) -> bool {
    let free = |provider: &Provider| {
        scope.allows.iter().any(|entry| entry.limits.is_empty() && permits(&entry.rule, provider))
            && !scope.restrictions.iter().any(|entry| permits(&entry.rule, provider))
    };

    actions.iter().filter(|action| action.id.to_string() == id).any(|action| action.providers.iter().any(free))
}

/// Whether the bunker can still loosen its own list under its own scope.
pub(super) fn can_loosen(scope: &ScopeModel, actions: &[Action]) -> bool {
    scope.lock == ScopeLock::Editable && LOOSENING_ACTIONS.iter().any(|id| runs_freely(scope, actions, id))
}
