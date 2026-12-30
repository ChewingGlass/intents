//! `chewing.glass/intents.scope.*`: the scope's authority changes a registry scope, and a creator
//! makes one. Each change names the scope, and the message prints every rule and limit that it adds
//! or replaces. A change of one value names the value that it replaces. `scope_entries` checks that
//! each entry is in canonical form.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};
use intents_render::base58;
use intents_spec::registry::scope::{
    EntryEffect, ScopeLimit, ScopeLock, MAX_ADDED_SCOPE_ENTRIES, MAX_NEW_SCOPE_ENTRIES, MAX_SCOPE_ENTRIES, SCOPE_SEED,
};
use intents_spec::registry::scope_rule::{EntryPrefix, ScopeRule};

use crate::builder::accounts::{push_instruction, REGISTRY};
use crate::builder::refusal::{Refusal, Stop};
use crate::builder::scope_entries::{compile, CompiledEntries};
use crate::scope_entry::scope_limit;
use crate::state::scope::ScopeAccount;
use crate::state::scope_change::SCOPE_CHANGE_SEED;
use crate::{
    CreateScopeArgs, EntryName, NarrowScopeArgs, ScopeAgeChangeV1, ScopeAuthorityChangeV1, ScopeChangeCancelV1,
    ScopeCreationV1, ScopeDelayChangeV1, ScopeFollowsChangeV1, ScopeGuardAdditionV1, ScopeGuardArgs,
    ScopeGuardRemovalV1, ScopeLockChangeV1, ScopeNarrowingV1, ScopeReplacement, ScopeUpdate, ScopeVersionAgeChangeV1,
    ScopeWideningV1,
};

type Built = core::result::Result<(), Stop>;

pub fn create(build: &mut Build<'_>, creator: &Address, change: &ScopeCreationV1<'_>) -> Built {
    let lock = parse_lock(change.lock)?;
    let scope = build.program_address(&[SCOPE_SEED, creator.as_ref(), &change.index.to_le_bytes()], &REGISTRY)?;
    let entries = compile(build, &change.entries)?;
    if entries.args.len() > MAX_NEW_SCOPE_ENTRIES {
        return Err(Refusal::TooManyScopeEntries.into());
    }

    let accounts = [Meta::writable_signer(creator), Meta::writable(&scope), Meta::readonly(&SYSTEM)];
    let args = CreateScopeArgs {
        index: change.index,
        authority: change.authority,
        lock: u8::from(lock),
        maximum_age: change.maximum_age,
        entries: entries.args,
    };

    push_instruction(
        build,
        &with_readonly(&accounts, &entries.version_accounts),
        &crate::instruction::ScopeCreate { args },
    )
}

pub fn widen(build: &mut Build<'_>, authority: &Address, change: &ScopeWideningV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;
    let entries = compile(build, &change.entries)?;
    stored.holds_more(entries.args.len())?;

    widen_compiled(build, authority, &change.scope, entries)
}

/// Widens `scope` by entries that `compile` built.
pub fn widen_compiled(build: &mut Build<'_>, authority: &Address, scope: &Address, entries: CompiledEntries) -> Built {
    let update = ScopeUpdate::Widen(entries.args);

    push_update(build, authority, scope, &entries.version_accounts, update)
}

/// A removed text is an allow rule, which names every allow entry of the rule, or a restriction in
/// the text that added it. `limit:<rule> entry <hash>` names a restriction by the Base58 SHA-256 of
/// the stored entry. It reads no interface and no mint, so it removes a restriction whose mint or
/// listing is gone. A replacement takes the place of the one allow entry of its rule.
pub fn narrow(build: &mut Build<'_>, authority: &Address, change: &ScopeNarrowingV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;
    let removals: Vec<Removal<'_>> = change.remove.iter().map(|text| Removal::of(text)).collect();
    let limited: Vec<String> = removals
        .iter()
        .filter_map(|removal| match removal {
            Removal::LimitText(text) => Some((*text).to_owned()),
            Removal::Allow(_) | Removal::Deny(_) | Removal::LimitEntry { .. } => None,
        })
        .collect();
    let CompiledEntries { mut args, version_accounts, .. } =
        compile(build, &[limited.as_slice(), &change.replace].concat())?;
    let replacements = args.split_off(limited.len());

    let mut removed_limits = args.iter();
    let removed: Vec<Vec<EntryName>> = removals
        .iter()
        .map(|removal| match removal {
            Removal::Allow(rule) => stored.names_of(rule),
            Removal::Deny(rule) => stored.restriction_name(rule, &[]).map(|name| alloc::vec![name]),
            Removal::LimitText(_) => {
                let entry = removed_limits.next().ok_or(Refusal::BadScopeLimit)?;
                let mut limits: Vec<ScopeLimit> = entry.limits.iter().map(scope_limit).collect();
                limits.sort_unstable();

                stored.restriction_name(&entry.rule, &limits).map(|name| alloc::vec![name])
            }
            Removal::LimitEntry { rule, hash } => stored.restriction_by_hash(rule, hash).map(|name| alloc::vec![name]),
        })
        .collect::<core::result::Result<_, _>>()?;

    let replace: Vec<ScopeReplacement> = replacements
        .into_iter()
        .map(|new_entry| {
            if new_entry.effect != EntryEffect::Allow.code() {
                return Err(Refusal::BadScopeLimit);
            }

            let [entry] = stored.names_of(&new_entry.rule)?[..] else { return Err(Refusal::AmbiguousScopeEntry) };
            Ok(ScopeReplacement { entry, new_entry })
        })
        .collect::<core::result::Result<_, _>>()?;

    let args = NarrowScopeArgs { remove: removed.concat(), replace };

    push_update(build, authority, &change.scope, &version_accounts, ScopeUpdate::Narrow(args))
}

/// One text of a narrowing's removals.
enum Removal<'t> {
    Allow(&'t str),
    Deny(&'t str),
    LimitText(&'t str),
    LimitEntry { rule: &'t str, hash: &'t str },
}

impl<'t> Removal<'t> {
    fn of(text: &'t str) -> Self {
        match EntryPrefix::split(text) {
            (EntryPrefix::Allow, rule) => Self::Allow(rule),
            (EntryPrefix::Deny, rule) => Self::Deny(rule),
            (EntryPrefix::Limit, rest) => match rest.split_once(" entry ") {
                Some((rule, hash)) if !rule.contains(" where ") => Self::LimitEntry { rule, hash },
                Some(_) | None => Self::LimitText(text),
            },
        }
    }
}

pub fn set_lock(build: &mut Build<'_>, authority: &Address, change: &ScopeLockChangeV1<'_>) -> Built {
    let lock = parse_lock(change.lock)?;
    let stored = StoredScope::read(build, &change.scope)?;

    build.output_bytes(lock_text(stored.0.lock().map_err(|_| Refusal::NoScope)?).as_bytes())?;
    let update = ScopeUpdate::SetLock(u8::from(lock));

    push_update(build, authority, &change.scope, &[], update)
}

pub fn set_maximum_age(build: &mut Build<'_>, authority: &Address, change: &ScopeAgeChangeV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;

    build.output_bytes(format!("{}", stored.0.maximum_age.get()).as_bytes())?;
    let update = ScopeUpdate::SetMaximumAge(change.seconds);

    push_update(build, authority, &change.scope, &[], update)
}

/// The output names the guards that the scope has before the change.
pub fn add_guard(build: &mut Build<'_>, authority: &Address, change: &ScopeGuardAdditionV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;
    build.output_bytes(stored.guards_text()?.as_bytes())?;

    let guard = ScopeGuardArgs { program: change.program, config: change.config };

    push_update(build, authority, &change.scope, &[], ScopeUpdate::AddGuard(guard))
}

pub fn remove_guard(build: &mut Build<'_>, authority: &Address, change: &ScopeGuardRemovalV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;
    build.output_bytes(stored.guards_text()?.as_bytes())?;

    let update = ScopeUpdate::RemoveGuard(change.program);

    push_update(build, authority, &change.scope, &[], update)
}

/// The followed scope is the first account after the instruction's own, where the registry checks
/// that it follows no scope.
pub fn set_follows(build: &mut Build<'_>, authority: &Address, change: &ScopeFollowsChangeV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;
    let previous = stored.0.follows().map(|scope| base58(&scope));
    build.output_bytes(previous.as_deref().unwrap_or("no scope").as_bytes())?;

    let followed: Vec<Address> = change.follows.into_iter().collect();
    let update = ScopeUpdate::SetFollows(change.follows);

    push_update(build, authority, &change.scope, &followed, update)
}

pub fn set_minimum_version_age(build: &mut Build<'_>, authority: &Address, change: &ScopeVersionAgeChangeV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;

    let header = &stored.0;
    let previous = format!(
        "{} seconds and {} builder slots",
        header.minimum_version_age_seconds.get(),
        header.minimum_builder_age_slots.get()
    );
    build.output_bytes(previous.as_bytes())?;
    let update = ScopeUpdate::SetMinimumVersionAge(change.minimum);

    push_update(build, authority, &change.scope, &[], update)
}

pub fn set_loosen_delay(build: &mut Build<'_>, authority: &Address, change: &ScopeDelayChangeV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;

    build.output_bytes(format!("{}", stored.0.loosen_delay_hours.get()).as_bytes())?;
    let update = ScopeUpdate::SetLoosenDelay(change.hours);

    push_update(build, authority, &change.scope, &[], update)
}

pub fn cancel_change(build: &mut Build<'_>, authority: &Address, change: &ScopeChangeCancelV1) -> Built {
    let pending = build.program_address(&[SCOPE_CHANGE_SEED, change.scope.as_ref()], &REGISTRY)?;
    let accounts = [Meta::readonly(&change.scope), Meta::signer(authority), Meta::writable(&pending)];

    push_instruction(build, &accounts, &crate::instruction::ScopeCancelChange {})
}

pub fn set_authority(build: &mut Build<'_>, authority: &Address, change: &ScopeAuthorityChangeV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;

    build.output_bytes(base58(&stored.0.authority).as_bytes())?;
    let update = ScopeUpdate::SetAuthority(change.new_authority);

    push_update(build, authority, &change.scope, &[], update)
}

/// The accounts of an instruction, then the remaining accounts that it reads.
fn with_readonly(accounts: &[Meta], remaining: &[Address]) -> Vec<Meta> {
    accounts.iter().copied().chain(remaining.iter().map(Meta::readonly)).collect()
}

fn push_update(
    build: &mut Build<'_>,
    authority: &Address,
    scope: &Address,
    remaining: &[Address],
    update: ScopeUpdate,
) -> Built {
    let pending = build.program_address(&[SCOPE_CHANGE_SEED, scope.as_ref()], &REGISTRY)?;
    let accounts =
        [Meta::writable(scope), Meta::writable_signer(authority), Meta::readonly(&SYSTEM), Meta::writable(&pending)];

    push_instruction(build, &with_readonly(&accounts, remaining), &crate::instruction::UpdateScope { update })
}

pub(crate) struct StoredScope(ScopeAccount);

impl StoredScope {
    pub(crate) fn read(build: &mut Build<'_>, scope: &Address) -> core::result::Result<Self, Stop> {
        let views = build.require_accounts(&[*scope])?;
        let view = views.first().ok_or(Refusal::NoScope)?;

        ScopeAccount::load(*view).map(Self).map_err(|_| Refusal::NoScope.into())
    }

    /// Refuses more than `MAX_ADDED_SCOPE_ENTRIES` in one change, and `added` entries that would pass
    /// `MAX_SCOPE_ENTRIES`, as `update_scope` does.
    pub(crate) fn holds_more(&self, added: usize) -> core::result::Result<(), Refusal> {
        if added > MAX_ADDED_SCOPE_ENTRIES {
            return Err(Refusal::TooManyAddedScopeEntries);
        }

        match self.0.as_slice().len().saturating_add(added) <= MAX_SCOPE_ENTRIES {
            true => Ok(()),
            false => Err(Refusal::TooManyScopeEntries),
        }
    }

    /// Whether a change that allows more waits for the scope's loosening delay.
    pub(crate) fn delays_loosening(&self) -> bool {
        self.0.loosen_delay_hours.get() > 0
    }

    /// The rule of each allow entry, once each.
    pub(crate) fn allow_rules(&self) -> core::result::Result<Vec<String>, Refusal> {
        let mut rules: Vec<String> = Vec::new();
        for entry in self.0.as_slice().iter().filter(|entry| entry.allows()) {
            let rule = entry.rule().map_err(|_| Refusal::NoScope)?;
            if !rules.iter().any(|held| held == rule) {
                rules.push(rule.into());
            }
        }

        Ok(rules)
    }

    /// The name of each allow entry of `rule`, which a narrowing names. A rule with no allow entry
    /// refuses.
    fn names_of(&self, rule: &str) -> core::result::Result<Vec<EntryName>, Refusal> {
        ScopeRule::parse(rule).map_err(|_| Refusal::BadScopeRule)?;
        let names: Vec<EntryName> = self
            .0
            .as_slice()
            .iter()
            .filter(|entry| entry.allows() && entry.rule().is_ok_and(|stored| stored == rule))
            .map(EntryName::of)
            .collect();

        match names.is_empty() {
            true => Err(Refusal::NoScopeEntry),
            false => Ok(names),
        }
    }

    /// The name of the restriction of `rule` with `limits`, which are sorted as the scope stores
    /// them. No limit names the deny of the rule.
    fn restriction_name(&self, rule: &str, limits: &[ScopeLimit]) -> core::result::Result<EntryName, Refusal> {
        ScopeRule::parse(rule).map_err(|_| Refusal::BadScopeRule)?;
        self.0
            .as_slice()
            .iter()
            .find(|entry| !entry.allows() && entry.rule() == Ok(rule) && entry.limits() == Ok(limits))
            .map(EntryName::of)
            .ok_or(Refusal::NoScopeEntry)
    }

    /// The name of the restriction of `rule` with limits whose SHA-256 is the Base58 `hash`.
    fn restriction_by_hash(&self, rule: &str, hash: &str) -> core::result::Result<EntryName, Refusal> {
        ScopeRule::parse(rule).map_err(|_| Refusal::BadScopeRule)?;
        self.0
            .as_slice()
            .iter()
            .filter(|entry| !entry.allows() && entry.rule() == Ok(rule) && entry.limits().is_ok_and(|l| !l.is_empty()))
            .map(EntryName::of)
            .find(|name| base58(&intents_spec::Address(name.hash)) == hash)
            .ok_or(Refusal::NoScopeEntry)
    }
}

fn parse_lock(text: &[u8]) -> core::result::Result<ScopeLock, Refusal> {
    match text {
        b"editable" => Ok(ScopeLock::Editable),
        b"narrowOnly" => Ok(ScopeLock::NarrowOnly),
        b"frozen" => Ok(ScopeLock::Frozen),
        _ => Err(Refusal::BadScopeLock),
    }
}

fn lock_text(lock: ScopeLock) -> &'static str {
    match lock {
        ScopeLock::Editable => "editable",
        ScopeLock::NarrowOnly => "narrowOnly",
        ScopeLock::Frozen => "frozen",
    }
}

impl StoredScope {
    /// `guard P (config C)` for each guard, joined by a comma, or `no guard`.
    fn guards_text(&self) -> core::result::Result<String, Refusal> {
        let guards = self.0.guards().map_err(|_| Refusal::NoScope)?;
        let texts: Vec<String> = guards
            .iter()
            .map(|guard| format!("guard {} (config {})", base58(&guard.program), base58(&guard.config)))
            .collect();

        Ok(match texts.is_empty() {
            true => "no guard".into(),
            false => texts.join(", "),
        })
    }
}
