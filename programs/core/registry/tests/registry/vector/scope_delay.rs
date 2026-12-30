//! The loosening delay of a scope. A tightening applies at once. A loosening or a new authority of a
//! scope with a delay applies only when the same change runs again after the delay, and the scope
//! authority can cancel it before then.

use intents_spec::registry::scope::{Scope, ScopeHeader, ScopeLock};
use registry::instruction as ix;
use registry::{MinimumAgeArgs, RegistryError, ScopeUpdate};

use super::scope::{capped, entry, Scopes};
use super::*;

pub(super) const DELAY_HOURS: u16 = 24;
pub(super) const DELAY_SECONDS: i64 = 24 * 3_600;

pub(super) struct Delayed {
    pub(super) setup: Setup,
    pub(super) scope: Scopes,
}

impl Delayed {
    pub(super) fn new() -> Result<Self, Failure> {
        let mut setup = Setup::new(definitions::SYSTEM_TRANSFER)?;
        let scope = Scopes::new();
        scope.create(&mut setup, vec![capped(SOL)], 300)?;
        let mut delayed = Self { setup, scope };
        delayed.change(ScopeUpdate::SetLoosenDelay(DELAY_HOURS))?;

        Ok(delayed)
    }

    pub(super) fn change(&mut self, update: ScopeUpdate) -> Result<TransactionMetadata, Failure> {
        self.scope.change(&mut self.setup, update, &self.scope.admin)
    }

    pub(super) fn cancel(&mut self) -> Result<TransactionMetadata, Failure> {
        let instruction = Instruction {
            program_id: registry::ID,
            accounts: vec![
                AccountMeta::new_readonly(self.scope.key, false),
                AccountMeta::new(self.scope.admin.pubkey(), true),
                AccountMeta::new(self.scope.pending(), false),
            ],
            data: anchor_lang::InstructionData::data(&ix::ScopeCancelChange {}),
        };

        send(&mut self.setup.svm, &[instruction], &[&self.scope.admin])
    }

    pub(super) fn header(&self) -> Result<ScopeHeader, Failure> {
        let data = self.setup.svm.get_account(&self.scope.key).ok_or_else(|| failure("missing scope".into()))?.data;

        Ok(*Scope::parse(&data).map_err(|error| failure(format!("{error:?}")))?.header)
    }

    fn entries(&self) -> Result<usize, Failure> {
        let data = self.setup.svm.get_account(&self.scope.key).ok_or_else(|| failure("missing scope".into()))?.data;

        Ok(Scope::parse(&data).map_err(|error| failure(format!("{error:?}")))?.entries.len())
    }

    /// Whether a change waits. The pending account holds the zero digest when none does.
    pub(super) fn pending(&self) -> bool {
        let digest = self
            .setup
            .svm
            .get_account(&self.scope.pending())
            .and_then(|account| account.data.get(16..48).map(<[u8]>::to_vec));

        digest.is_some_and(|digest| digest != [0; 32])
    }

    pub(super) fn advance(&mut self, seconds: i64) {
        let mut clock = self.setup.svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp = clock.unix_timestamp.saturating_add(seconds);
        self.setup.svm.set_sysvar(&clock);
    }
}

fn widen() -> ScopeUpdate {
    ScopeUpdate::Widen(vec![entry("org:solana.org", vec![])])
}

#[test]
fn a_tightening_applies_at_once_under_a_delay() {
    let mut delayed = Delayed::new().unwrap();
    assert_eq!(delayed.header().unwrap().loosen_delay_hours.get(), DELAY_HOURS);

    delayed.change(ScopeUpdate::SetMaximumAge(120)).unwrap();
    delayed.change(ScopeUpdate::SetLoosenDelay(2 * DELAY_HOURS)).unwrap();
    let header = delayed.header().unwrap();
    assert_eq!(header.maximum_age.get(), 120);
    assert_eq!(header.loosen_delay_hours.get(), 2 * DELAY_HOURS);
    assert!(!delayed.pending());
}

#[test]
fn a_widening_applies_only_when_it_runs_again_after_the_delay() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(widen()).unwrap();
    assert_eq!(delayed.entries().unwrap(), 1);
    assert!(delayed.pending());

    delayed.advance(DELAY_SECONDS - 1);
    let early = delayed.change(widen()).unwrap_err();
    assert!(early.is(RegistryError::ScopeChangeNotReady), "{early}");
    assert_eq!(delayed.entries().unwrap(), 1);

    delayed.advance(1);
    delayed.change(widen()).unwrap();
    assert_eq!(delayed.entries().unwrap(), 2);
    assert!(!delayed.pending());
}

#[test]
fn a_lower_minimum_age_waits_and_a_higher_one_applies_at_once() {
    let mut delayed = Delayed::new().unwrap();
    let stored = |delayed: &Delayed| {
        let header = delayed.header().unwrap();
        [header.minimum_version_age_seconds.get(), header.minimum_builder_age_slots.get()]
    };
    let minimum = |version_seconds, builder_slots| {
        ScopeUpdate::SetMinimumVersionAge(MinimumAgeArgs { version_seconds, builder_slots })
    };
    delayed.change(minimum(500, 500)).unwrap();
    assert_eq!(stored(&delayed), [500, 500]);
    assert!(!delayed.pending());

    delayed.change(minimum(600, 100)).unwrap();
    assert!(delayed.pending());
    assert_eq!(stored(&delayed), [500, 500]);

    delayed.advance(DELAY_SECONDS);
    delayed.change(minimum(600, 100)).unwrap();
    assert_eq!(stored(&delayed), [600, 100]);
}

#[test]
fn the_authority_cancels_a_pending_loosening() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(ScopeUpdate::SetMaximumAge(600)).unwrap();
    assert!(delayed.pending());

    delayed.cancel().unwrap();
    assert!(!delayed.pending());
    delayed.advance(DELAY_SECONDS);
    delayed.change(ScopeUpdate::SetMaximumAge(600)).unwrap();
    assert_eq!(delayed.header().unwrap().maximum_age.get(), 300);
    assert!(delayed.pending());
}

#[test]
fn a_new_authority_waits_for_the_delay() {
    let mut delayed = Delayed::new().unwrap();
    let next = Address::new_unique();
    delayed.change(ScopeUpdate::SetAuthority(next)).unwrap();
    assert_eq!(delayed.header().unwrap().authority.0, delayed.scope.admin.pubkey().to_bytes());

    delayed.advance(DELAY_SECONDS);
    delayed.change(ScopeUpdate::SetAuthority(next)).unwrap();
    assert_eq!(delayed.header().unwrap().authority.0, next.to_bytes());
}

/// A lock applies at once, so a handover that skipped the delay under a lock would skip it always.
#[test]
fn a_new_authority_waits_under_every_lock() {
    for lock in [ScopeLock::NarrowOnly, ScopeLock::Frozen] {
        let mut delayed = Delayed::new().unwrap();
        let next = Address::new_unique();
        delayed.change(ScopeUpdate::SetLock(lock.code())).unwrap();
        delayed.change(ScopeUpdate::SetAuthority(next)).unwrap();
        assert_eq!(delayed.header().unwrap().authority.0, delayed.scope.admin.pubkey().to_bytes());
        assert!(delayed.pending());

        delayed.advance(DELAY_SECONDS);
        delayed.change(ScopeUpdate::SetAuthority(next)).unwrap();
        assert_eq!(delayed.header().unwrap().authority.0, next.to_bytes());
    }
}

#[test]
fn the_authority_of_a_frozen_scope_cancels_a_pending_handover() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(ScopeUpdate::SetLock(ScopeLock::Frozen.code())).unwrap();
    delayed.change(ScopeUpdate::SetAuthority(Address::new_unique())).unwrap();
    assert!(delayed.pending());

    delayed.cancel().unwrap();

    assert!(!delayed.pending());
}

#[test]
fn a_shorter_delay_and_a_removed_guard_wait_for_the_delay() {
    let mut delayed = Delayed::new().unwrap();
    let guard = registry::ScopeGuardArgs { program: scope_guard::ID, config: Address::new_unique() };
    delayed.change(ScopeUpdate::AddGuard(guard)).unwrap();
    assert_eq!(guard_count(&delayed).unwrap(), 1);

    delayed.change(ScopeUpdate::RemoveGuard(scope_guard::ID)).unwrap();
    assert_eq!(guard_count(&delayed).unwrap(), 1);
    delayed.change(ScopeUpdate::SetLoosenDelay(0)).unwrap();
    assert_eq!(delayed.header().unwrap().loosen_delay_hours.get(), DELAY_HOURS);

    delayed.advance(DELAY_SECONDS);
    delayed.change(ScopeUpdate::SetLoosenDelay(0)).unwrap();
    assert_eq!(delayed.header().unwrap().loosen_delay_hours.get(), 0);
    assert!(delayed.setup.svm.get_account(&delayed.scope.pending()).is_none_or(|account| account.lamports == 0));
    delayed.change(ScopeUpdate::RemoveGuard(scope_guard::ID)).unwrap();
    assert_eq!(guard_count(&delayed).unwrap(), 0);
}

fn guard_count(delayed: &Delayed) -> Result<usize, Failure> {
    delayed.header()?.guards().map(<[_]>::len).map_err(|error| failure(format!("{error:?}")))
}

/// An applied shortening clears its pending change. A later raise is then not undone by the same
/// shortening in one run.
#[test]
fn an_applied_shorter_delay_cannot_apply_again_after_a_raise() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(ScopeUpdate::SetLoosenDelay(2 * DELAY_HOURS)).unwrap();
    delayed.change(ScopeUpdate::SetLoosenDelay(DELAY_HOURS)).unwrap();
    delayed.advance(2 * DELAY_SECONDS);
    delayed.change(ScopeUpdate::SetLoosenDelay(DELAY_HOURS)).unwrap();
    assert_eq!(delayed.header().unwrap().loosen_delay_hours.get(), DELAY_HOURS);
    assert!(!delayed.pending());

    delayed.change(ScopeUpdate::SetLoosenDelay(720)).unwrap();
    delayed.change(ScopeUpdate::SetLoosenDelay(DELAY_HOURS)).unwrap();
    assert_eq!(delayed.header().unwrap().loosen_delay_hours.get(), 720);
    assert!(delayed.pending());
}

/// A change never applies under a delay that it was not recorded for.
#[test]
fn an_applied_delay_clears_a_pending_loosening() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(widen()).unwrap();
    delayed.change(ScopeUpdate::SetLoosenDelay(2 * DELAY_HOURS)).unwrap();
    assert!(!delayed.pending());

    delayed.advance(2 * DELAY_SECONDS);
    delayed.change(widen()).unwrap();
    assert_eq!(delayed.entries().unwrap(), 1);

    delayed.advance(2 * DELAY_SECONDS);
    delayed.change(widen()).unwrap();
    assert_eq!(delayed.entries().unwrap(), 2);
}

#[test]
fn a_raised_delay_does_not_revive_an_expired_loosening() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(widen()).unwrap();
    delayed.advance(3 * DELAY_SECONDS);
    delayed.change(ScopeUpdate::SetLoosenDelay(3 * DELAY_HOURS)).unwrap();

    delayed.change(widen()).unwrap();

    assert_eq!(delayed.entries().unwrap(), 1);
    assert!(delayed.pending());
}

#[test]
fn a_second_loosening_replaces_the_one_that_waits() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(widen()).unwrap();
    delayed.change(ScopeUpdate::SetMaximumAge(600)).unwrap();
    delayed.advance(DELAY_SECONDS);

    delayed.change(widen()).unwrap();
    assert_eq!(delayed.entries().unwrap(), 1);

    delayed.change(ScopeUpdate::SetMaximumAge(600)).unwrap();
    assert_eq!(delayed.header().unwrap().maximum_age.get(), 300);
}

#[test]
fn a_raised_lock_refuses_a_ready_loosening() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(widen()).unwrap();
    delayed.change(ScopeUpdate::SetLock(ScopeLock::NarrowOnly.code())).unwrap();
    delayed.advance(DELAY_SECONDS);

    let locked = delayed.change(widen()).unwrap_err();

    assert!(locked.is(RegistryError::ScopeLocked), "{locked}");
    assert_eq!(delayed.entries().unwrap(), 1);
}

/// A ready change stays ready for one delay, and at least for the longest guard timing, so a second
/// run that waits for a guard can land. A later run records it again.
#[test]
fn a_ready_loosening_expires_after_the_longest_guard_timing() {
    let limit = i64::from(intents_spec::limits::GUARD_TIMING_LIMIT_SECONDS);
    let mut delayed = Delayed::new().unwrap();
    delayed.change(widen()).unwrap();

    delayed.advance(DELAY_SECONDS + limit);
    delayed.change(widen()).unwrap();
    assert_eq!(delayed.entries().unwrap(), 1);
    assert!(delayed.pending());

    delayed.advance(DELAY_SECONDS);
    delayed.change(widen()).unwrap();
    assert_eq!(delayed.entries().unwrap(), 2);
}

/// An invalid loosening fails on its first run, so it never waits as pending.
#[test]
fn an_invalid_loosening_is_refused_before_it_waits() {
    let mut delayed = Delayed::new().unwrap();
    delayed.change(widen()).unwrap();
    delayed.advance(DELAY_SECONDS);
    delayed.change(widen()).unwrap();

    let duplicate = delayed.change(widen()).unwrap_err();
    assert!(duplicate.is(RegistryError::InvalidScope), "{duplicate}");
    let age = delayed.change(ScopeUpdate::SetMaximumAge(u32::MAX)).unwrap_err();
    assert!(age.is(RegistryError::InvalidScope), "{age}");
    let guard = registry::ScopeGuardArgs { program: scope_guard::ID, config: Address::new_unique() };
    delayed.change(ScopeUpdate::AddGuard(guard)).unwrap();
    let guard = registry::ScopeGuardArgs { program: registry::ID, config: Address::new_unique() };
    let registry_guard = delayed.change(ScopeUpdate::AddGuard(guard)).unwrap_err();
    assert!(registry_guard.is(RegistryError::InvalidScope), "{registry_guard}");
    assert!(!delayed.pending());
}
