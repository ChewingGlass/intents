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

/// The input of a payout that a label book limit names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LimitedInput {
    /// The recipient, whose entry must be able to receive funds.
    Recipient,
    /// The sender, which is always the bunker's vault.
    Sender,
    Other,
}

/// Whether the book holds an entry that a send can use under an `in label book` value that names
/// `kind`, on the `input` of the payout. `fixed` is the address that an `==` limit on the same input
/// fixes. The bunker can also add a label.
pub(super) type LabelsUsable<'a> = &'a dyn Fn(&[u8; 32], LimitedInput, Option<&[u8; 32]>) -> bool;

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

/// What the limits on one input ask of its value: the kind of its book entry, and the address that
/// an `==` limit fixes.
struct InputDemand {
    input: [u8; 32],
    kind: Option<[u8; 32]>,
    fixed: Option<[u8; 32]>,
}

/// Sets `held` to `value`. `false` when it holds another value, which no input value meets too.
fn agree(held: &mut Option<[u8; 32]>, value: [u8; 32]) -> bool {
    *held.get_or_insert(value) == value
}

/// The demand of each input of `limits`. `None` when two limits on one input ask for different
/// kinds or fix different addresses: one value meets at most one of each.
fn input_demands<'l>(limits: impl Iterator<Item = &'l HeldLimit>) -> Option<Vec<InputDemand>> {
    let mut demands: Vec<InputDemand> = Vec::new();
    for limit in limits {
        let kind = (limit.op == Some(ScopeOp::InLabelBook)).then_some(limit.book_kind);
        if kind.is_none() && limit.fixed.is_none() {
            continue;
        }

        let at = match demands.iter().position(|demand| demand.input == limit.input) {
            Some(at) => at,
            None => {
                demands.push(InputDemand { input: limit.input, kind: None, fixed: None });
                demands.len().checked_sub(1)?
            }
        };
        let demand = demands.get_mut(at)?;
        let kind_agrees = kind.is_none_or(|kind| agree(&mut demand.kind, kind));
        let fixed_agrees = limit.fixed.is_none_or(|fixed| agree(&mut demand.fixed, fixed));
        if !kind_agrees || !fixed_agrees {
            return None;
        }
    }

    Some(demands)
}

/// Whether some intent of `payout` passes `limits`, which every one of them checks on the same
/// address: an allow entry's limits and the limits of every restriction of the provider.
fn limits_pass(limits: &[&HeldLimit], payout: &Payout, labels_usable: LabelsUsable<'_>) -> bool {
    let Some(demands) = input_demands(limits.iter().copied()) else { return false };
    let role = |input: [u8; 32]| match input {
        _ if payout.recipients.contains(&input) => LimitedInput::Recipient,
        _ if input == payout.sender => LimitedInput::Sender,
        _ => LimitedInput::Other,
    };
    let usable = |demand: &InputDemand| match demand.kind {
        Some(kind) => labels_usable(&kind, role(demand.input), demand.fixed.as_ref()),
        None => true,
    };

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
        action.payout.as_ref().is_some_and(|payout| action.providers.iter().any(|provider| runs(provider, payout)))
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
