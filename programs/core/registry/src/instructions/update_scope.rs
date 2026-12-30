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

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use anchor_lang::{wincode, AccountClose, BORSH_CONFIG};
use bytemuck::bytes_of;
use intents_spec::registry::scope::{ScopeEntry, ScopeHeader, ScopeLock, MAX_SCOPE_ENTRIES};
use intents_spec::wire::{Checked, PodU16, PodU64};

use crate::error::RegistryError;
use crate::scope_entry::{compile_entry, limits, maximum_age, ScopeEntryArgs};
use crate::state::scope::{set_entries, sort_unique, ScopeAccount};
use crate::state::scope_change::{Readiness, ScopeChangeV1, SCOPE_CHANGE_SEED};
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
    pub remove: Vec<[u8; 32]>,
    pub replace: Vec<ScopeReplacement>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeReplacement {
    pub entry_hash: [u8; 32],
    pub new_entry: ScopeEntryArgs,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ScopeGuardArgs {
    pub program: Address,
    pub config: Address,
}

/// The scope that an update leaves. `entries` is `None` when the update keeps them.
pub(super) struct Revision {
    pub(super) header: ScopeHeader,
    entries: Option<Vec<ScopeEntry>>,
    pub(super) effect: Effect,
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
        let keep_entries = |header, effect| Revision { header, entries: None, effect };

        Ok(match self {
            Self::Widen(added) => {
                let mut entries = widened(scope.as_slice(), added, remaining)?;
                let added = entries.get(scope.as_slice().len()..).unwrap_or_default();
                let effect = Effect::loosens_if(added.is_empty() || added.iter().any(ScopeEntry::allows));
                sort_unique(&mut entries)?;

                Revision { header, entries: Some(entries), effect }
            }
            Self::Narrow(args) => {
                let narrowed = narrowed(scope.as_slice(), args, remaining)?;

                Revision {
                    header,
                    entries: Some(narrowed.entries),
                    effect: Effect::loosens_if(narrowed.removes_restriction),
                }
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

/// The stored entries, then the added ones, in one list that the heap holds once.
fn widened(stored: &[ScopeEntry], added: &[ScopeEntryArgs], remaining: &[AccountView]) -> Result<Vec<ScopeEntry>> {
    let mut entries = Vec::with_capacity(stored.len().saturating_add(added.len()));
    entries.extend_from_slice(stored);
    added.iter().try_for_each(|arg| {
        entries.push(compile_entry(arg, remaining)?);

        Ok::<_, Error>(())
    })?;

    Ok(entries)
}

/// The entries that a narrowing leaves. A removed restriction loosens the scope.
struct Narrowed {
    entries: Vec<ScopeEntry>,
    removes_restriction: bool,
}

/// A replacement takes the place of its old entry, so the heap holds the entries once.
fn narrowed(entries: &[ScopeEntry], args: &NarrowScopeArgs, remaining: &[AccountView]) -> Result<Narrowed> {
    let mut entries = entries.to_vec();

    for change in &args.replace {
        let index = position_of(&entries, &change.entry_hash)?;
        let new = compile_entry(&change.new_entry, remaining)?;
        let old = entries.get_mut(index).ok_or(RegistryError::InvalidScope)?;
        let allows = old.allows() && new.allows();
        require!(allows && old.key == new.key && tightens(limits(old)?, limits(&new)?)?, RegistryError::ScopeLocked);
        *old = new;
    }

    let mut removes_restriction = false;
    for hash in &args.remove {
        removes_restriction |= !entries.swap_remove(position_of(&entries, hash)?).allows();
    }

    Ok(Narrowed { entries, removes_restriction })
}

fn position_of(entries: &[ScopeEntry], hash: &[u8; 32]) -> Result<usize> {
    let index = entries.iter().position(|entry| &anchor_lang::sha256(bytes_of(entry)) == hash);

    index.ok_or_else(|| RegistryError::InvalidScope.into())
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
            Some(mut entries) => set_entries(&mut self.scope, &mut entries, &self.authority),
            None => Ok(()),
        }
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
