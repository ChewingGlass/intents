//! `chewing.glass/intents.scope.*`: the scope's authority changes a registry scope, and a creator
//! makes one. Each change names the scope, and the message prints every rule and limit that it adds
//! or replaces. A change of one value names the value that it replaces. `scope_entries` checks that
//! each entry is in canonical form.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::{AnchorSerialize, Discriminator};
use bytemuck::bytes_of;
use intents_builder::programs::SYSTEM;
use intents_builder::{Build, Meta};
use intents_render::base58;
use intents_spec::registry::scope::{Scope, ScopeEntry, ScopeHeader, ScopeLock, SCOPE_DISCRIMINATOR, SCOPE_SEED};
use intents_spec::registry::scope_rule::ScopeRule;

use crate::builder::accounts::{push_instruction, REGISTRY};
use crate::builder::refusal::{Refusal, Stop};
use crate::builder::scope_entries::{compile, CompiledEntries};
use crate::state::owned_data;
use crate::state::scope_change::SCOPE_CHANGE_SEED;
use crate::{
    CreateScopeArgs, NarrowScopeArgs, ScopeAgeChangeV1, ScopeAuthorityChangeV1, ScopeChangeCancelV1, ScopeCreationV1,
    ScopeDelayChangeV1, ScopeFollowsChangeV1, ScopeGuardAdditionV1, ScopeGuardArgs, ScopeGuardRemovalV1,
    ScopeLockChangeV1, ScopeNarrowingV1, ScopeReplacement, ScopeWideningV1,
};

type Built = core::result::Result<(), Stop>;

pub fn create(build: &mut Build<'_>, creator: &Address, change: &ScopeCreationV1<'_>) -> Built {
    let lock = parse_lock(change.lock)?;
    let scope = build.program_address(&[SCOPE_SEED, creator.as_ref(), &change.index.to_le_bytes()], &REGISTRY)?;
    let entries = compile(build, &change.entries)?;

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
        &with_versions(&accounts, &entries.version_accounts),
        &crate::instruction::ScopeCreate { args },
    )
}

pub fn widen(build: &mut Build<'_>, authority: &Address, change: &ScopeWideningV1) -> Built {
    StoredScope::read(build, &change.scope)?;
    let entries = compile(build, &change.entries)?;

    let instruction = crate::instruction::ScopeWiden { args: entries.args };

    push_loosening(build, authority, &change.scope, &entries.version_accounts, &instruction)
}

pub fn narrow(build: &mut Build<'_>, authority: &Address, change: &ScopeNarrowingV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;
    let removed: Vec<Vec<[u8; 32]>> =
        change.remove.iter().map(|rule| stored.hashes_of(rule)).collect::<core::result::Result<_, _>>()?;
    let replacements = compile(build, &change.replace)?;
    let CompiledEntries { args, version_accounts } = replacements;
    let replace: Vec<ScopeReplacement> = args
        .into_iter()
        .map(|new_entry| {
            let [entry_hash] = stored.hashes_of(&new_entry.rule)?[..] else { return Err(Refusal::AmbiguousScopeEntry) };
            Ok(ScopeReplacement { entry_hash, new_entry })
        })
        .collect::<core::result::Result<_, _>>()?;

    let args = NarrowScopeArgs { remove: removed.concat(), replace };

    push_change(build, authority, &change.scope, &version_accounts, &crate::instruction::ScopeNarrow { args })
}

pub fn set_lock(build: &mut Build<'_>, authority: &Address, change: &ScopeLockChangeV1<'_>) -> Built {
    let lock = parse_lock(change.lock)?;
    let stored = StoredScope::read(build, &change.scope)?;

    build.output_bytes(lock_text(stored.header.lock().map_err(|_| Refusal::NoScope)?).as_bytes())?;
    let instruction = crate::instruction::ScopeSetLock { lock: u8::from(lock) };

    push_change(build, authority, &change.scope, &[], &instruction)
}

pub fn set_maximum_age(build: &mut Build<'_>, authority: &Address, change: &ScopeAgeChangeV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;

    build.output_bytes(format!("{}", stored.header.maximum_age.get()).as_bytes())?;
    let instruction = crate::instruction::ScopeSetMaximumAge { seconds: change.seconds };

    push_loosening(build, authority, &change.scope, &[], &instruction)
}

/// The output names the guards that the scope has before the change.
pub fn add_guard(build: &mut Build<'_>, authority: &Address, change: &ScopeGuardAdditionV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;
    build.output_bytes(stored.guards_text()?.as_bytes())?;

    let guard = ScopeGuardArgs { program: change.program, config: change.config };

    push_change(build, authority, &change.scope, &[], &crate::instruction::ScopeAddGuard { guard })
}

pub fn remove_guard(build: &mut Build<'_>, authority: &Address, change: &ScopeGuardRemovalV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;
    build.output_bytes(stored.guards_text()?.as_bytes())?;

    let instruction = crate::instruction::ScopeRemoveGuard { program: change.program };

    push_loosening(build, authority, &change.scope, &[], &instruction)
}

/// The followed scope is the first account after the instruction's own, where the registry checks
/// that it follows no scope.
pub fn set_follows(build: &mut Build<'_>, authority: &Address, change: &ScopeFollowsChangeV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;
    let previous = stored.header.follows().map(|scope| base58(&scope));
    build.output_bytes(previous.as_deref().unwrap_or("no scope").as_bytes())?;

    let followed: Vec<Address> = change.follows.into_iter().collect();
    let instruction = crate::instruction::ScopeSetFollows { follows: change.follows };

    push_loosening(build, authority, &change.scope, &followed, &instruction)
}

pub fn set_loosen_delay(build: &mut Build<'_>, authority: &Address, change: &ScopeDelayChangeV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;

    build.output_bytes(format!("{}", stored.header.loosen_delay_hours.get()).as_bytes())?;
    let instruction = crate::instruction::ScopeSetLoosenDelay { hours: change.hours };

    push_loosening(build, authority, &change.scope, &[], &instruction)
}

pub fn cancel_change(build: &mut Build<'_>, authority: &Address, change: &ScopeChangeCancelV1) -> Built {
    let pending = build.program_address(&[SCOPE_CHANGE_SEED, change.scope.as_ref()], &REGISTRY)?;
    let accounts = [Meta::readonly(&change.scope), Meta::signer(authority), Meta::writable(&pending)];

    push_instruction(build, &accounts, &crate::instruction::ScopeCancelChange {})
}

pub fn set_authority(build: &mut Build<'_>, authority: &Address, change: &ScopeAuthorityChangeV1) -> Built {
    let stored = StoredScope::read(build, &change.scope)?;

    build.output_bytes(base58(&stored.header.authority).as_bytes())?;
    let instruction = crate::instruction::ScopeSetAuthority { authority: change.new_authority };

    push_loosening(build, authority, &change.scope, &[], &instruction)
}

/// The accounts of an instruction, then the version accounts that it reads.
fn with_versions(accounts: &[Meta], versions: &[Address]) -> Vec<Meta> {
    accounts.iter().copied().chain(versions.iter().map(Meta::readonly)).collect()
}

fn push_change(
    build: &mut Build<'_>,
    authority: &Address,
    scope: &Address,
    versions: &[Address],
    instruction: &(impl Discriminator + AnchorSerialize),
) -> Built {
    let accounts = [Meta::writable(scope), Meta::writable_signer(authority), Meta::readonly(&SYSTEM)];

    push_instruction(build, &with_versions(&accounts, versions), instruction)
}

/// A change that waits for the scope's loosening delay when it loosens the scope.
fn push_loosening(
    build: &mut Build<'_>,
    authority: &Address,
    scope: &Address,
    versions: &[Address],
    instruction: &(impl Discriminator + AnchorSerialize),
) -> Built {
    let pending = build.program_address(&[SCOPE_CHANGE_SEED, scope.as_ref()], &REGISTRY)?;
    let accounts =
        [Meta::writable(scope), Meta::writable_signer(authority), Meta::readonly(&SYSTEM), Meta::writable(&pending)];

    push_instruction(build, &with_versions(&accounts, versions), instruction)
}

/// The header and entries of a scope account, copied out of the account.
struct StoredScope {
    header: ScopeHeader,
    entries: Vec<ScopeEntry>,
}

impl StoredScope {
    fn read(build: &mut Build<'_>, scope: &Address) -> core::result::Result<Self, Stop> {
        let views = build.require_accounts(&[*scope])?;
        let view = views.first().ok_or(Refusal::NoScope)?;
        let data = owned_data(view, &SCOPE_DISCRIMINATOR).map_err(|_| Refusal::NoScope)?;
        let parsed = Scope::parse(&data).map_err(|_| Refusal::NoScope)?;

        Ok(Self { header: *parsed.header, entries: parsed.entries.to_vec() })
    }

    /// The SHA-256 of each entry of `rule`, which a narrowing names. A rule with no entry refuses.
    fn hashes_of(&self, rule: &str) -> core::result::Result<Vec<[u8; 32]>, Refusal> {
        ScopeRule::parse(rule).map_err(|_| Refusal::BadScopeRule)?;
        let hashes: Vec<[u8; 32]> = self
            .entries
            .iter()
            .filter(|entry| entry.rule().is_ok_and(|stored| stored == rule))
            .map(|entry| anchor_lang::sha256(bytes_of(entry)))
            .collect();

        match hashes.is_empty() {
            true => Err(Refusal::NoScopeEntry),
            false => Ok(hashes),
        }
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
        let guards = self.header.guards().map_err(|_| Refusal::NoScope)?;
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
