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

/// Whether a send to the book's entries of the kind that an `in label book` value names can reach
/// anyone: the book holds such a recipient, or the bunker can add one.
pub(super) type LabelsUsable<'a> = &'a dyn Fn(&[u8; 32]) -> bool;

/// Whether some intent of `payout` passes `limit`. A zero bound on the amount moves nothing.
fn passes(limit: &HeldLimit, payout: &Payout, labels_usable: LabelsUsable<'_>) -> bool {
    match limit.op {
        Some(ScopeOp::InLabelBook) => labels_usable(&limit.book_kind),
        Some(ScopeOp::Equal | ScopeOp::Less | ScopeOp::AtMost) => {
            !(limit.zero && payout.amount.is_some_and(|amount| amount == limit.input))
        }
        Some(ScopeOp::Greater | ScopeOp::AtLeast) => true,
        None => false,
    }
}

fn entry_passes(entry: &HeldEntry, payout: &Payout, labels_usable: LabelsUsable<'_>) -> bool {
    entry.limits.iter().all(|limit| passes(limit, payout, labels_usable))
}

/// Whether some intent of an action that pays out runs under `scope`: an allow entry whose limits
/// pass permits a provider, and no restriction of that provider refuses every such intent.
pub(super) fn pays_out(scope: &ScopeModel, actions: &[Action], labels_usable: LabelsUsable<'_>) -> bool {
    let runs = |provider: &Provider, payout: &Payout| {
        let allowed = scope
            .allows
            .iter()
            .any(|entry| permits(&entry.rule, provider) && entry_passes(entry, payout, labels_usable));
        let refused = scope.restrictions.iter().any(|entry| {
            permits(&entry.rule, provider) && (entry.limits.is_empty() || !entry_passes(entry, payout, labels_usable))
        });

        allowed && !refused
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
