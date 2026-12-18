//! The relay fee of `execute`: the principal pays it to the fee payer after the steps, and only a
//! principal that signs and is not the fee payer can pay one.

use anchor_v2_testing::Signer;
use intents_program_testing::definitions;
use registry::RegistryError;

use crate::client::system_program;
use crate::execute::{BundleTerms, Transfer};
use crate::svm::{lamports, send_plan, SOL};

const RELAY_FEE: u64 = 5_000;

fn relayed(setup: &Transfer, relay_fee: Option<u64>) -> BundleTerms {
    BundleTerms { principal: Some(setup.from.pubkey()), relay_fee, ..BundleTerms::default() }
}

#[test]
fn execute_pays_the_relay_fee_to_the_fee_payer_after_the_steps() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), 2 * SOL).unwrap();
    let bundle = setup.bundle_with(&[step], &relayed(&setup, Some(RELAY_FEE))).unwrap();
    let before = lamports(&setup.svm, &setup.from.pubkey());

    setup.send(&bundle).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.from.pubkey()), before - 2 * SOL - RELAY_FEE);
    assert_eq!(lamports(&setup.svm, &setup.to.pubkey()), 2 * SOL);
}

#[test]
fn a_relay_fee_without_a_principal_or_of_zero_fails() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let unpaid = BundleTerms { relay_fee: Some(RELAY_FEE), ..BundleTerms::default() };

    for terms in [unpaid, relayed(&setup, Some(0))] {
        let bundle = setup.bundle_with(std::slice::from_ref(&step), &terms).unwrap();
        let failed = setup.send(&bundle).unwrap_err();

        assert!(failed.is(RegistryError::RelayFeeInvalid), "{failed}");
    }
}

/// A principal signs the call. The fee payer cannot be the principal, because it would pay the
/// relay fee to itself.
#[test]
fn a_principal_must_sign_and_must_not_be_the_fee_payer() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let fee_payer = BundleTerms { principal: Some(setup.fee_payer.pubkey()), ..BundleTerms::default() };
    let bundle = setup.bundle_with(std::slice::from_ref(&step), &fee_payer).unwrap();
    let failed = setup.send(&bundle).unwrap_err();
    assert!(failed.is(RegistryError::RelayFeeInvalid), "{failed}");

    let mut bundle = setup.bundle_with(&[step], &relayed(&setup, None)).unwrap();
    let execute = &mut bundle.transaction.instructions[0];
    let from = crate::intents::spec_address(&setup.from.pubkey());
    execute.accounts.iter_mut().filter(|meta| meta.address == from).for_each(|meta| {
        meta.role = intents_spec::AccountRole::new(meta.role.writable(), false);
    });
    let failed = send_plan(&mut setup.svm, &bundle, &[&setup.fee_payer]).unwrap_err();

    assert!(failed.is(RegistryError::PrincipalNotSigner), "{failed}");
}

/// A user who also pays the fee declares no principal. The key signs the transaction itself, so a
/// scope or a guard of its own cannot bind it, and the bundle runs.
#[test]
fn a_user_who_pays_the_fee_runs_with_no_principal() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    setup.fee_payer = setup.from.insecure_clone();
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();

    send_plan(&mut setup.svm, &bundle, &[&setup.fee_payer]).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.to.pubkey()), SOL);
}

#[test]
fn a_bundle_with_no_step_needs_a_relay_fee() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let empty = setup.bundle_with(&[], &relayed(&setup, None)).unwrap();
    let failed = setup.send(&empty).unwrap_err();
    assert!(failed.is(RegistryError::NoSteps), "{failed}");

    let fee_only = setup.bundle_with(&[], &relayed(&setup, Some(RELAY_FEE))).unwrap();
    let before = lamports(&setup.svm, &setup.from.pubkey());
    setup.send(&fee_only).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.from.pubkey()), before - RELAY_FEE);
}
