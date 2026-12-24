//! A scope that follows another. `execute` enforces the followed scope's entries once the own scope
//! is `Enforced`. The tests write `follows` into the scope account, as `ScopeUpdate::SetFollows` does after
//! its delay.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the fixtures panic like the tests that call them"
)]

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::Signer;
use intents_planner::AccountMeta;
use intents_program_testing::definitions;
use intents_spec::registry::scope::ScopeHeader;
use intents_spec::AccountRole;
use registry::RegistryError;

use crate::client::system_program;
use crate::execute::{enforce, BundleTerms, Transfer};
use crate::intents::spec_address;
use crate::svm::{funded, lamports, SOL};
use crate::vector::own_scope;

/// The offset of `follows` in a scope account, after the 8-byte discriminator.
const FOLLOWS: usize = 8 + core::mem::offset_of!(ScopeHeader, follows);

/// Writes `followed` as the scope that the own scope of `follower` follows.
pub fn follow(svm: &mut LiteSVM, follower: &Address, followed: &Address) {
    let address = own_scope::address(follower);
    let mut account = svm.get_account(&address).unwrap();
    account.data[FOLLOWS..FOLLOWS + 32].copy_from_slice(followed.as_ref());
    svm.set_account(address, account).unwrap();
}

/// The own scope of a new key, with the entries of `rules`.
pub fn scope_with(setup: &mut Transfer, rules: &[&str]) -> Address {
    let owner = funded(&mut setup.svm, SOL).unwrap();
    own_scope::set_defaults(&mut setup.svm, rules).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &owner.pubkey()).unwrap();

    own_scope::address(&owner.pubkey())
}

fn naming(scopes: &[Address]) -> BundleTerms {
    let readonly = |scope: &Address| AccountMeta { address: spec_address(scope), role: AccountRole::Readonly };

    BundleTerms { accounts: scopes.iter().map(readonly).collect(), ..BundleTerms::default() }
}

/// The follower's own entries refuse the transfer, and they do not count: the followed scope's
/// entries decide.
#[test]
fn a_follower_runs_under_the_followed_scope_only() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let refusing = scope_with(&mut setup, &["org:solana.org"]);
    let allowing = scope_with(&mut setup, &["org:chewing.glass"]);
    own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    enforce(&mut setup.svm, &setup.from).unwrap();

    follow(&mut setup.svm, &setup.from.pubkey(), &refusing);
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = setup.bundle_with(&[step], &naming(&[refusing])).unwrap();
    let failed = setup.send(&bundle).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");

    follow(&mut setup.svm, &setup.from.pubkey(), &allowing);
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = setup.bundle_with(&[step], &naming(&[allowing])).unwrap();
    setup.send(&bundle).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.to.pubkey()), SOL);
}

/// The followed scope governs by its own entries. The scope that it follows governs only its own
/// principal, so a later follow of the followed scope does not stop the follower.
#[test]
fn a_followed_scope_that_follows_another_still_governs_by_its_own_entries() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let leader = funded(&mut setup.svm, SOL).unwrap();
    own_scope::set_defaults(&mut setup.svm, &["org:chewing.glass"]).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &leader.pubkey()).unwrap();
    let last = scope_with(&mut setup, &["org:solana.org"]);
    own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    enforce(&mut setup.svm, &setup.from).unwrap();
    follow(&mut setup.svm, &leader.pubkey(), &last);
    let leader_scope = own_scope::address(&leader.pubkey());
    follow(&mut setup.svm, &setup.from.pubkey(), &leader_scope);

    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = setup.bundle_with(&[step], &naming(&[leader_scope])).unwrap();
    setup.send(&bundle).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.to.pubkey()), SOL);
}

#[test]
fn a_missing_followed_scope_fails() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let leader = scope_with(&mut setup, &["org:chewing.glass"]);
    own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    follow(&mut setup.svm, &setup.from.pubkey(), &leader);

    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();
    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::ScopeMissing), "{failed}");
}
