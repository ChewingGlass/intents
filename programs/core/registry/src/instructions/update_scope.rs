//! A change to a scope by its authority. A tightening applies at once. While the scope's delay is
//! nonzero, the first run of a loosening records it as pending, and only a second run of the same
//! update while it is ready applies it (`ScopeChangeV1::readiness`). The scope authority cancels a
//! pending update.
//! Each update is checked before the delay, so an invalid one never waits. An added allow entry
//! loosens and an added restriction tightens. A widening with no entry loosens, so a narrow-only
//! scope refuses every widening that adds no restriction. A removed allow entry tightens and a removed
//! restriction loosens. A replacement takes the place of an allow entry only.
//! The pending account exists while the scope has a delay, so a loosening moves no lamports. A
//! definition that loosens a scope then needs no rent allowance.
//! An update edits the stored entries in place. The heap holds only the entries that its arguments
//! add or replace.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::{wincode, AccountClose, BORSH_CONFIG};
use bytemuck::bytes_of;
use intents_spec::registry::scope::{
    EntryEffect, ScopeEntry, ScopeHeader, ScopeLock, MAX_ADDED_SCOPE_ENTRIES, MAX_SCOPE_ENTRIES,
};
use intents_spec::wire::{Checked, PodU16, PodU64};

use crate::error::RegistryError;
use crate::scope_entry::{compile_entries, compile_entry, limits, maximum_age, ScopeEntryArgs};
use crate::state::scope::{sort_unique, ScopeAccount};
use crate::state::scope_change::{Readiness, ScopeChangeV1, SCOPE_CHANGE_SEED};
use crate::state::tail::{insert, remove};
use crate::state::{spec_address, MaybeCreated};
use crate::verify::guard_target;
use crate::verify::scope::tightens;

const SECONDS_PER_HOUR: u64 = 3_600;
const SCOPE_CHANGE_LEN: usize = 8 + core::mem::size_of::<ScopeChangeV1>();

#[derive(Accounts)]
pub struct UpdateScope {
    #[account(mut)]
    pub scope: ScopeAccount,
    #[account(mut, address = scope.authority() @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    pub system_program: Program<System>,
    /// Exists while the scope has a delay.
    #[account(mut, seeds = [SCOPE_CHANGE_SEED, scope.address().as_ref()], bump)]
    pub pending: MaybeCreated<Account<ScopeChangeV1>>,
}

#[derive(Accounts)]
pub struct CancelScopeChange {
    pub scope: ScopeAccount,
    #[account(address = scope.authority() @ RegistryError::WrongAuthority)]
    pub authority: Signer,
    #[account(mut, seeds = [SCOPE_CHANGE_SEED, scope.address().as_ref()], bump)]
    pub pending: Account<ScopeChangeV1>,
}

/// `Widen` and `Narrow` read the version accounts that their entries name from the remaining
/// accounts. The wallet setup writes the borsh tags by hand, so a new variant goes at the end.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub enum ScopeUpdate {
    Widen(Vec<ScopeEntryArgs>),
    Narrow(NarrowScopeArgs),
    SetMaximumAge(u32),
    AddGuard(ScopeGuardArgs),
    RemoveGuard(Address),
    /// The first remaining account is the followed scope, which must itself follow no scope.
    SetFollows(Option<Address>),
    SetLock(u8),
    SetAuthority(Address),
    /// In hours.
    SetLoosenDelay(u16),
    SetMinimumVersionAge(MinimumAgeArgs),
}

/// A version waits `version_seconds` after its release, and a builder deploy waits `builder_slots`,
/// because the program data records a deploy only as a slot.
#[derive(Clone, Copy, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct MinimumAgeArgs {
    pub version_seconds: u64,
    pub builder_slots: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct NarrowScopeArgs {
    pub remove: Vec<EntryName>,
    pub replace: Vec<ScopeReplacement>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeReplacement {
    pub entry: EntryName,
    pub new_entry: ScopeEntryArgs,
}

/// A stored entry: its key, which a binary search finds, and the SHA-256 of the whole entry, which
/// picks one of the entries of that key.
#[derive(Clone, Copy, AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct EntryName {
    pub key: [u8; 32],
    pub hash: [u8; 32],
}

impl EntryName {
    pub fn of(entry: &ScopeEntry) -> Self {
        Self { key: entry.key, hash: anchor_lang::sha256(bytes_of(entry)) }
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeGuardArgs {
    pub program: Address,
    pub config: Address,
}

/// The scope that an update leaves.
pub(super) struct Revision {
    pub(super) header: ScopeHeader,
    entries: EntryEdit,
    pub(super) effect: Effect,
}

/// What an update does to the stored entries.
enum EntryEdit {
    Keep,
    /// Sorted, and each one new to the scope.
    Add(Vec<ScopeEntry>),
    Narrow(Narrowing),
}

#[derive(Clone, Copy)]
pub(super) enum Effect {
    Tightens,
    Loosens,
    /// A new authority could cancel the owner's pending updates, so a handover waits like a
    /// loosening. No lock forbids it.
    HandsOver,
}

impl Effect {
    fn loosens_if(loosens: bool) -> Self {
        if loosens {
            Self::Loosens
        } else {
            Self::Tightens
        }
    }

    /// Whether the update waits for the scope's delay. Refuses an update that `lock` forbids.
    pub(super) fn waits_under(self, lock: ScopeLock) -> Result<bool> {
        match (self, lock) {
            (Self::HandsOver, ScopeLock::Editable | ScopeLock::NarrowOnly | ScopeLock::Frozen)
            | (Self::Loosens, ScopeLock::Editable) => Ok(true),
            (Self::Tightens, ScopeLock::Editable | ScopeLock::NarrowOnly) => Ok(false),
            (Self::Loosens, ScopeLock::NarrowOnly | ScopeLock::Frozen) | (Self::Tightens, ScopeLock::Frozen) => {
                Err(RegistryError::ScopeLocked.into())
            }
        }
    }
}

impl ScopeUpdate {
    /// The checks that read only the update, the scope, and the followed scope.
    pub fn check(&self, ctx: &mut Context<UpdateScope>) -> Result<()> {
        let remaining = ctx.remaining_accounts();
        let scope = &ctx.accounts.scope;

        match self {
            Self::AddGuard(guard) => require!(guard.program != crate::ID, RegistryError::InvalidScope),
            Self::SetFollows(Some(target)) => check_followed(target, scope, remaining)?,
            Self::SetLock(lock) => {
                let lock = ScopeLock::try_from(*lock).map_err(|_| RegistryError::InvalidScope)?;
                require!(lock.code() > scope.current_lock()?.code(), RegistryError::ScopeLocked);
            }
            Self::SetAuthority(authority) => require!(*authority != Address::default(), RegistryError::WrongAuthority),
            Self::Widen(added) => {
                require!(added.len() <= MAX_ADDED_SCOPE_ENTRIES, RegistryError::TooManyAddedScopeEntries);
                let count = scope.as_slice().len().saturating_add(added.len());
                require!(count <= MAX_SCOPE_ENTRIES, RegistryError::TooManyScopeEntries);
            }
            Self::Narrow(_)
            | Self::SetMaximumAge(_)
            | Self::RemoveGuard(_)
            | Self::SetFollows(None)
            | Self::SetLoosenDelay(_)
            | Self::SetMinimumVersionAge(_) => (),
        }

        Ok(())
    }

    /// Its own frame: the copies of the header overflow the 4 KB frame of `update_scope` inline.
    #[inline(never)]
    pub(super) fn revise(&self, scope: &ScopeAccount, remaining: &[AccountView]) -> Result<Revision> {
        let header = scope.enforced();
        let keep_entries = |header, effect| Revision { header, entries: EntryEdit::Keep, effect };

        Ok(match self {
            Self::Widen(added) => {
                let added = added_entries(scope.as_slice(), added, remaining)?;
                let effect = Effect::loosens_if(added.is_empty() || added.iter().any(ScopeEntry::allows));

                Revision { header, entries: EntryEdit::Add(added), effect }
            }
            Self::Narrow(args) => {
                let narrowing = narrowing(scope.as_slice(), args, remaining)?;
                let effect = Effect::loosens_if(narrowing.removes_restriction(scope.as_slice()));

                Revision { header, entries: EntryEdit::Narrow(narrowing), effect }
            }
            Self::SetMaximumAge(seconds) => {
                let effect = Effect::loosens_if(*seconds > header.maximum_age.get());

                keep_entries(ScopeHeader { maximum_age: maximum_age(*seconds)?, ..header }, effect)
            }
            Self::AddGuard(guard) => {
                let target = guard_target(&guard.program, &guard.config)?;
                let guards = header.guards.with_added(target).map_err(|_| RegistryError::InvalidScope)?;

                keep_entries(ScopeHeader { guards, ..header }, Effect::Tightens)
            }
            Self::RemoveGuard(program) => {
                let guards = header.guards.without(&spec_address(program)).map_err(|_| RegistryError::InvalidScope)?;

                keep_entries(ScopeHeader { guards, ..header }, Effect::Loosens)
            }
            // A followed scope replaces every setting of this one, so a change of it always loosens.
            Self::SetFollows(follows) => {
                let follows = follows.as_ref().map(spec_address).unwrap_or_default();

                keep_entries(ScopeHeader { follows, ..header }, Effect::Loosens)
            }
            Self::SetLock(lock) => {
                let lock = ScopeLock::try_from(*lock).map_err(|_| RegistryError::InvalidScope)?;

                keep_entries(ScopeHeader { lock: Checked::new(lock), ..header }, Effect::Tightens)
            }
            Self::SetAuthority(authority) => {
                keep_entries(ScopeHeader { authority: spec_address(authority), ..header }, Effect::HandsOver)
            }
            Self::SetLoosenDelay(hours) => {
                let effect = Effect::loosens_if(*hours < header.loosen_delay_hours.get());

                keep_entries(ScopeHeader { loosen_delay_hours: PodU16::new(*hours), ..header }, effect)
            }
            Self::SetMinimumVersionAge(minimum) => {
                let loosens = minimum.version_seconds < header.minimum_version_age_seconds.get()
                    || minimum.builder_slots < header.minimum_builder_age_slots.get();
                let header = ScopeHeader {
                    minimum_version_age_seconds: PodU64::new(minimum.version_seconds),
                    minimum_builder_age_slots: PodU64::new(minimum.builder_slots),
                    ..header
                };

                keep_entries(header, Effect::loosens_if(loosens))
            }
        })
    }

    /// Names the update in the pending account.
    fn digest(&self) -> Result<[u8; 32]> {
        let bytes = wincode::config::serialize(self, BORSH_CONFIG).map_err(|_| ProgramError::BorshIoError)?;

        Ok(anchor_lang::sha256(&bytes))
    }
}

/// The added entries, sorted. Each one passes `ScopeEntry::check`, and none equals another entry.
#[inline(never)]
fn added_entries(stored: &[ScopeEntry], args: &[ScopeEntryArgs], remaining: &[AccountView]) -> Result<Vec<ScopeEntry>> {
    let mut added = compile_entries(args, remaining)?;
    added.iter().try_for_each(ScopeEntry::check).map_err(|_| RegistryError::InvalidScope)?;
    sort_unique(&mut added)?;
    let held = added.iter().any(|entry| stored.binary_search_by(|stored| stored.compare(entry)).is_ok());
    require!(!held, RegistryError::InvalidScope);

    Ok(added)
}

/// A narrowing, resolved against the stored order. Each position names a different stored entry.
struct Narrowing {
    replaced: Vec<Replacement>,
    /// Sorted.
    removed: Vec<usize>,
}

struct Replacement {
    position: usize,
    entry: ScopeEntry,
}

impl Narrowing {
    fn removes_restriction(&self, stored: &[ScopeEntry]) -> bool {
        self.removed.iter().any(|at| stored.get(*at).is_some_and(|entry| !entry.allows()))
    }

    fn names(&self, position: usize) -> bool {
        self.removed.binary_search(&position).is_ok()
            || self.replaced.iter().any(|replaced| replaced.position == position)
    }
}

/// A replacement takes the place of an allow entry of its key, with limits that tighten the old ones.
/// The scope that the narrowing leaves holds each entry once.
#[inline(never)]
fn narrowing(stored: &[ScopeEntry], args: &NarrowScopeArgs, remaining: &[AccountView]) -> Result<Narrowing> {
    let replaced = args
        .replace
        .iter()
        .map(|change| {
            let position = position_of(stored, &change.entry)?;
            let new = compile_entry(&change.new_entry, remaining)?;
            new.check().map_err(|_| RegistryError::InvalidScope)?;
            let old = stored.get(position).ok_or(RegistryError::InvalidScope)?;
            let allows = old.allows() && new.allows();
            require!(
                allows && old.key == new.key && tightens(limits(old)?, limits(&new)?)?,
                RegistryError::ScopeLocked
            );

            Ok(Replacement { position, entry: new })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut removed = args.remove.iter().map(|name| position_of(stored, name)).collect::<Result<Vec<_>>>()?;
    removed.sort_unstable();

    let mut named: Vec<usize> =
        removed.iter().copied().chain(replaced.iter().map(|replaced| replaced.position)).collect();
    named.sort_unstable();
    require!(named.windows(2).all(|pair| matches!(pair, [left, right] if left < right)), RegistryError::InvalidScope);

    let narrowing = Narrowing { replaced, removed };
    narrowing.replaced.iter().enumerate().try_for_each(|(at, replaced)| {
        let others = narrowing.replaced.iter().skip(at.saturating_add(1)).map(|other| &other.entry);
        let kept = key_range(stored, EntryEffect::Allow, &replaced.entry.key).filter(|at| !narrowing.names(*at));
        let mut equal =
            others.chain(kept.filter_map(|at| stored.get(at))).filter(|other| other.compare(&replaced.entry).is_eq());
        require!(equal.next().is_none(), RegistryError::InvalidScope);

        Ok::<_, Error>(())
    })?;

    Ok(narrowing)
}

/// The positions of the entries of `effect` and `key`. The entries sort by effect, then by key.
fn key_range(entries: &[ScopeEntry], effect: EntryEffect, key: &[u8; 32]) -> core::ops::Range<usize> {
    let effect = Checked::new(effect);
    let start = entries.partition_point(|entry| (entry.effect, entry.key) < (effect, *key));
    let end = entries.partition_point(|entry| (entry.effect, entry.key) <= (effect, *key));

    start..end
}

/// The position of the stored entry that `name` names. Only the entries of its key are hashed.
fn position_of(entries: &[ScopeEntry], name: &EntryName) -> Result<usize> {
    let mut named = [EntryEffect::Allow, EntryEffect::Restrict]
        .into_iter()
        .flat_map(|effect| key_range(entries, effect, &name.key));
    let hashes_to =
        |at: &usize| entries.get(*at).is_some_and(|entry| anchor_lang::sha256(bytes_of(entry)) == name.hash);

    named.find(hashes_to).ok_or_else(|| RegistryError::InvalidScope.into())
}

fn check_followed(target: &Address, scope: &ScopeAccount, remaining: &[AccountView]) -> Result<()> {
    require!(target != scope.address(), RegistryError::InvalidScope);
    let account = remaining.first().filter(|account| account.address() == target);
    let followed = ScopeAccount::load(*account.ok_or(RegistryError::InvalidScope)?)?;
    require!(followed.follows().is_none(), RegistryError::InvalidScope);

    Ok(())
}

impl UpdateScope {
    /// Whether `update` stays pending after this run. A run of the pending update while it is ready
    /// clears it, and the caller applies it. A run before then refuses. Any other run records the
    /// update as pending, in place of the one that waited.
    fn stays_pending(&mut self, update: &ScopeUpdate, bump: u8) -> Result<bool> {
        let delay_hours = self.scope.loosen_delay_hours.get();
        if delay_hours == 0 {
            return Ok(false);
        }

        let digest = update.digest()?;
        let now = u64::try_from(Clock::get()?.unix_timestamp).map_err(|_| RegistryError::InvalidScope)?;
        let delay = u64::from(delay_hours).checked_mul(SECONDS_PER_HOUR).ok_or(ProgramError::ArithmeticOverflow)?;
        let stored = self.open_pending(bump)?;
        if stored.is_valid() && stored.digest == digest {
            match stored.readiness(now, delay)? {
                Readiness::Waiting => return Err(RegistryError::ScopeChangeNotReady.into()),
                Readiness::Ready => {
                    **stored = ScopeChangeV1::none();

                    return Ok(false);
                }
                Readiness::Expired => (),
            }
        }

        **stored = ScopeChangeV1::new(digest, now);

        Ok(true)
    }

    fn apply(&mut self, revision: Revision) -> Result<()> {
        *self.scope = revision.header.into();

        match revision.entries {
            EntryEdit::Keep => Ok(()),
            EntryEdit::Add(added) => added.iter().try_for_each(|entry| {
                let at = self.scope.as_slice().binary_search_by(|stored| stored.compare(entry));

                insert(
                    &mut self.scope,
                    at.err().ok_or(RegistryError::InvalidScope)?,
                    core::slice::from_ref(entry),
                    &self.authority,
                )
            }),
            EntryEdit::Narrow(narrowing) => self.narrow(narrowing),
        }
    }

    /// Overwrites each replaced entry, takes out each removed one, then sorts the entries of each
    /// replaced key again, because a replacement can change the order of its limits only.
    fn narrow(&mut self, narrowing: Narrowing) -> Result<()> {
        for replaced in &narrowing.replaced {
            *self.scope.get_mut(replaced.position).ok_or(RegistryError::InvalidScope)? = replaced.entry;
        }

        for at in narrowing.removed.iter().rev() {
            remove(&mut self.scope, *at, 1, *self.authority.account())?;
        }

        narrowing.replaced.iter().try_for_each(|replaced| {
            let range = key_range(self.scope.as_slice(), EntryEffect::Allow, &replaced.entry.key);
            let entries = self.scope.as_mut_slice().get_mut(range).ok_or(RegistryError::InvalidScope)?;
            entries.sort_unstable_by(ScopeEntry::compare);

            Ok(())
        })
    }

    /// The pending account. It is created with no change when it is missing. The authority pays its
    /// rent once, when it sets a delay, so a later loosening moves no lamports.
    fn open_pending(&mut self, bump: u8) -> Result<&mut Account<ScopeChangeV1>> {
        let missing = self.pending.existing().is_none();
        let seeds = [SCOPE_CHANGE_SEED, self.scope.address().as_ref(), &[bump]];
        let pending = self.pending.get_or_create(&self.authority, SCOPE_CHANGE_LEN, &seeds, &crate::ID)?;
        if missing {
            **pending = ScopeChangeV1::none();
        }

        Ok(pending)
    }

    /// Closes the pending account when the scope has no delay left. The authority takes its rent.
    fn close_pending(&mut self) -> Result<()> {
        match &mut self.pending {
            MaybeCreated::Existing(pending) => pending.close(*self.authority.account()),
            MaybeCreated::Missing(_) => Ok(()),
        }
    }
}

/// An applied delay clears the pending change, so a change never waits under two delays. A delay of
/// zero closes the pending account.
pub fn update_scope(ctx: &mut Context<UpdateScope>, update: ScopeUpdate) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let accounts = &mut ctx.accounts;
    let revision = update.revise(&accounts.scope, remaining)?;
    let waits = revision.effect.waits_under(accounts.scope.current_lock()?)?;
    if waits && accounts.stays_pending(&update, ctx.bumps.pending)? {
        return Ok(());
    }

    accounts.apply(revision)?;

    match update {
        ScopeUpdate::SetLoosenDelay(0) => accounts.close_pending(),
        ScopeUpdate::SetLoosenDelay(_) => {
            **accounts.open_pending(ctx.bumps.pending)? = ScopeChangeV1::none();

            Ok(())
        }
        ScopeUpdate::Widen(_)
        | ScopeUpdate::Narrow(_)
        | ScopeUpdate::SetMaximumAge(_)
        | ScopeUpdate::AddGuard(_)
        | ScopeUpdate::RemoveGuard(_)
        | ScopeUpdate::SetFollows(_)
        | ScopeUpdate::SetLock(_)
        | ScopeUpdate::SetAuthority(_)
        | ScopeUpdate::SetMinimumVersionAge(_) => Ok(()),
    }
}

/// Clears the pending change. The account stays for the next loosening.
pub fn scope_cancel_change(ctx: &mut Context<CancelScopeChange>) -> Result<()> {
    *ctx.accounts.pending = ScopeChangeV1::none();

    Ok(())
}
