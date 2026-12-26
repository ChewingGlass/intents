//! The guards and the followed scope of a scope. A new guard is a tightening and applies at once.
//! A removed guard and a change of the followed scope are loosenings, which wait for the delay.

use anchor_lang::prelude::ProgramError;
use intents_spec::registry::scope::{GuardTarget, MAX_GUARDS};
use registry::instruction as ix;
use registry::{RegistryError, ScopeGuardArgs, ScopeUpdate};

use super::scope_delay::{Delayed, DELAY_SECONDS};
use super::*;

impl Delayed {
    fn guards(&self) -> Result<Vec<GuardTarget>, Failure> {
        Ok(self.header()?.guards().map_err(|error| failure(format!("{error:?}")))?.to_vec())
    }

    fn add_guard(&mut self, program: Address) -> Result<TransactionMetadata, Failure> {
        self.change(ScopeUpdate::AddGuard(ScopeGuardArgs { program, config: Address::new_unique() }))
    }

    /// `SetFollows` with the followed scope as the first remaining account.
    fn set_follows(&mut self, follows: Option<Address>) -> Result<TransactionMetadata, Failure> {
        let accounts = [
            AccountMeta::new(self.scope.key, false),
            AccountMeta::new(self.scope.admin.pubkey(), true),
            AccountMeta::new_readonly(Address::default(), false),
            AccountMeta::new(self.scope.pending(), false),
        ]
        .into_iter()
        .chain(follows.map(|scope| AccountMeta::new_readonly(scope, false)))
        .collect();
        let data = anchor_lang::InstructionData::data(&ix::UpdateScope { update: ScopeUpdate::SetFollows(follows) });
        let instruction = Instruction { program_id: registry::ID, accounts, data };

        send(&mut self.setup.svm, &[instruction], &[&self.scope.admin])
    }

    /// A copy of the scope at a new address, which follows no scope.
    fn other_scope(&mut self) -> Result<Address, Failure> {
        let other = Address::new_unique();
        let account = self.setup.svm.get_account(&self.scope.key).ok_or_else(|| failure("missing scope".into()))?;
        self.setup.svm.set_account(other, account).map_err(|error| failure(format!("{error:?}")))?;

        Ok(other)
    }
}

#[test]
fn adding_a_guard_applies_at_once_and_removing_one_waits() {
    let mut delayed = Delayed::new().unwrap();
    delayed.add_guard(scope_guard::ID).unwrap();
    assert_eq!(delayed.guards().unwrap().len(), 1);

    delayed.change(ScopeUpdate::RemoveGuard(scope_guard::ID)).unwrap();
    assert_eq!(delayed.guards().unwrap().len(), 1);
    assert!(delayed.pending());

    delayed.advance(DELAY_SECONDS);
    delayed.change(ScopeUpdate::RemoveGuard(scope_guard::ID)).unwrap();
    assert!(delayed.guards().unwrap().is_empty());
}

/// Every guard that the scope stores names the executor that the registry derives for its program,
/// after an addition, a pending removal and the removal that applies.
#[test]
fn each_stored_guard_names_its_derived_executor() {
    let mut delayed = Delayed::new().unwrap();
    let programs: Vec<Address> = (0..3).map(|_| Address::new_unique()).collect();
    programs.iter().for_each(|program| drop(delayed.add_guard(*program).unwrap()));
    let derived = |guards: Vec<GuardTarget>| {
        guards.iter().all(|guard| {
            let program = Address::new_from_array(guard.program.0);
            let config = Address::new_from_array(guard.config.0);

            *guard == crate::intents::guard_target(&program, &config)
        })
    };
    assert!(derived(delayed.guards().unwrap()));

    let first = programs[0];
    delayed.change(ScopeUpdate::RemoveGuard(first)).unwrap();
    assert!(delayed.pending() && derived(delayed.guards().unwrap()));

    delayed.advance(DELAY_SECONDS);
    delayed.change(ScopeUpdate::RemoveGuard(first)).unwrap();
    let kept = delayed.guards().unwrap();
    assert_eq!(kept.len(), 2);
    assert!(derived(kept));
}

#[test]
fn a_fifth_guard_fails() {
    let mut delayed = Delayed::new().unwrap();
    let programs: Vec<Address> = (0..MAX_GUARDS).map(|_| Address::new_unique()).collect();
    programs.iter().for_each(|program| drop(delayed.add_guard(*program).unwrap()));

    let fifth = delayed.add_guard(Address::new_unique()).unwrap_err();
    assert!(fifth.is(RegistryError::InvalidScope), "{fifth}");
    let listed: Vec<Address> =
        delayed.guards().unwrap().iter().map(|guard| Address::new_from_array(guard.program.0)).collect();
    assert_eq!(listed, programs);
}

#[test]
fn a_duplicate_guard_and_a_missing_guard_fail() {
    let mut delayed = Delayed::new().unwrap();
    delayed.add_guard(scope_guard::ID).unwrap();

    let duplicate = delayed.add_guard(scope_guard::ID).unwrap_err();
    assert!(duplicate.is(RegistryError::InvalidScope), "{duplicate}");
    let missing = delayed.change(ScopeUpdate::RemoveGuard(Address::new_unique())).unwrap_err();
    assert!(missing.is(RegistryError::InvalidScope), "{missing}");
    assert!(!delayed.pending());
}

#[test]
fn a_follows_change_waits_for_the_loosen_delay() {
    let mut delayed = Delayed::new().unwrap();
    let followed = delayed.other_scope().unwrap();
    delayed.set_follows(Some(followed)).unwrap();
    assert_eq!(delayed.header().unwrap().follows(), None);

    delayed.advance(DELAY_SECONDS);
    delayed.set_follows(Some(followed)).unwrap();
    assert_eq!(delayed.header().unwrap().follows(), Some(spec_address(&followed)));

    delayed.set_follows(None).unwrap();
    assert_eq!(delayed.header().unwrap().follows(), Some(spec_address(&followed)));
}

#[test]
fn a_scope_cannot_follow_itself_a_follower_or_an_account_that_is_no_scope() {
    let mut delayed = Delayed::new().unwrap();
    let own = delayed.scope.key;
    let itself = delayed.set_follows(Some(own)).unwrap_err();
    assert!(itself.is(RegistryError::InvalidScope), "{itself}");

    let stranger = delayed.set_follows(Some(Address::new_unique())).unwrap_err();
    assert!(stranger.is(ProgramError::UninitializedAccount), "{stranger}");

    let follower = delayed.other_scope().unwrap();
    let mut account = delayed.setup.svm.get_account(&follower).unwrap();
    account.data[8 + 76..8 + 108].copy_from_slice(&[7; 32]);
    delayed.setup.svm.set_account(follower, account).unwrap();
    let chain = delayed.set_follows(Some(follower)).unwrap_err();
    assert!(chain.is(RegistryError::InvalidScope), "{chain}");
    assert!(!delayed.pending());
}

#[test]
fn a_narrow_only_scope_cannot_change_follows() {
    let mut delayed = Delayed::new().unwrap();
    let followed = delayed.other_scope().unwrap();
    delayed.change(ScopeUpdate::SetLock(1)).unwrap();

    let follows = delayed.set_follows(Some(followed)).unwrap_err();
    assert!(follows.is(RegistryError::ScopeLocked), "{follows}");
    delayed.add_guard(scope_guard::ID).unwrap();
    let removal = delayed.change(ScopeUpdate::RemoveGuard(scope_guard::ID)).unwrap_err();
    assert!(removal.is(RegistryError::ScopeLocked), "{removal}");
}
