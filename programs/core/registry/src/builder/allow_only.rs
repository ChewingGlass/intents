//! `AllowOnlyScopeEntries`: the allow rules of a scope become a stated set in one change, for a
//! story such as "only allow actions from <organization>". The builder widens the scope by the
//! rules that it lacks, then narrows away every other allow rule, as `WidenScope` and `NarrowScope`
//! do. So the registry checks the lock and the delay alike. Restrictions stay. The output names
//! the rules that go. Under a loosening delay an added rule would wait while the removals apply at
//! once, which leaves the scope without the rule that it keeps, so the builder refuses it.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::Build;
use intents_spec::registry::scope_rule::ScopeRule;

use crate::builder::refusal::{Refusal, Stop};
use crate::builder::update_scope::{narrow, widen, StoredScope};
use crate::{ScopeAllowOnlyV1, ScopeNarrowingV1, ScopeWideningV1};

type Built = core::result::Result<(), Stop>;

pub fn allow_only(build: &mut Build<'_>, authority: &Address, change: &ScopeAllowOnlyV1<'_>) -> Built {
    let start = core::str::from_utf8(change.start).map_err(|_| Refusal::BadEntryValue)?;
    let mut kept: Vec<String> = Vec::new();
    for value in &change.values {
        let rule = kept_rule(start, value)?;
        if !kept.contains(&rule) {
            kept.push(rule);
        }
    }

    let stored = StoredScope::read(build, &change.scope)?;
    let held = stored.allow_rules()?;
    let added: Vec<String> = kept.iter().filter(|rule| !held.contains(rule)).cloned().collect();
    let removed: Vec<String> = held.into_iter().filter(|rule| !kept.contains(rule)).collect();
    if added.is_empty() && removed.is_empty() {
        return Err(Refusal::AllowsOnlyThese.into());
    }

    if !added.is_empty() && !removed.is_empty() && stored.delays_loosening() {
        return Err(Refusal::DelayedAllowOnly.into());
    }

    if !added.is_empty() {
        widen(build, authority, &ScopeWideningV1 { scope: change.scope, entries: added })?;
    }

    if !removed.is_empty() {
        let narrowing = ScopeNarrowingV1 { scope: change.scope, remove: removed.clone(), replace: Vec::new() };
        narrow(build, authority, &narrowing)?;
    }

    let gone = match removed.is_empty() {
        true => String::from("no rule"),
        false => removed.join(", "),
    };
    build.output_bytes(gone.as_bytes())?;

    Ok(())
}

/// A value holds no space, so it cannot add a limit to the rule that the implementation states.
fn kept_rule(start: &str, value: &str) -> core::result::Result<String, Refusal> {
    let plain =
        !value.is_empty() && !value.chars().any(|character| character.is_whitespace() || character.is_control());
    if !plain {
        return Err(Refusal::BadEntryValue);
    }

    let rule = format!("{start}{value}");
    ScopeRule::parse(&rule).map_err(|_| Refusal::BadScopeRule)?;

    Ok(rule)
}
