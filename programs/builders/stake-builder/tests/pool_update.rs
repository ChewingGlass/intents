//! The planner against `build_pool_update_v1`, the pool's epoch update as its own action. One text
//! updates at most 16 validators, from the first that the epoch has not updated, and the text that
//! reaches the last one also updates the balance.

mod pool;

use anchor_v2_testing::Signer;
use intents_builder::refusal::Refuses as _;
use intents_planner::PlanError;
use stake_builder::refusal::Refusal;

use pool::*;

#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn report(name: &str, plan: &intents_planner::Plan) {
    let accounts = plan.transaction.accounts().len();
    println!("{name}: {accounts} accounts, {} compute units", plan.units_consumed);
}

#[test]
fn a_due_pool_is_current_after_its_update() {
    let mut setup = setup(UPDATED_EPOCH + 1).unwrap();
    with_validators(&mut setup.svm, 16).unwrap();
    let plan = plan_update(&setup).unwrap();
    report("update of 16 validators", &plan);
    assert_eq!(calls(&plan), update_calls(16, true));

    let before = setup.svm.get_balance(&setup.owner.pubkey());
    run_update(&mut setup).unwrap();

    assert_eq!(u64_at(&setup.svm, &POOL, LAST_UPDATE_EPOCH), Some(UPDATED_EPOCH + 1));
    assert_eq!(setup.svm.get_balance(&setup.owner.pubkey()), before);
}

#[test]
fn a_current_pool_refuses_the_update_before_it_is_signed() {
    let setup = setup(UPDATED_EPOCH).unwrap();

    let refusal = Refusal::PoolCurrent.text();
    let expected = PlanError::Refused { code: refusal.code.into(), message: refusal.message.into() };
    assert_eq!(plan_update(&setup).err(), Some(expected));
}

/// 40 validators take three texts: 16, 16, then 8 with the balance.
#[test]
fn a_long_list_updates_in_parts() {
    let mut setup = setup(UPDATED_EPOCH + 1).unwrap();
    with_validators(&mut setup.svm, 40).unwrap();

    assert_eq!(run_update(&mut setup).unwrap(), update_calls(16, false));
    assert_eq!(u64_at(&setup.svm, &POOL, LAST_UPDATE_EPOCH), Some(UPDATED_EPOCH));
    assert_eq!(run_update(&mut setup).unwrap(), update_calls(16, false));
    assert_eq!(run_update(&mut setup).unwrap(), update_calls(8, true));
    assert_eq!(u64_at(&setup.svm, &POOL, LAST_UPDATE_EPOCH), Some(UPDATED_EPOCH + 1));

    assert!(plan_update(&setup).is_err());
    assert_eq!(plan_deposit(&setup).map(|plan| calls(&plan)).ok(), Some(deposit_calls()));
}

/// Another party ran the same part first. The text still lands, and the pool token supply does not
/// change.
#[test]
fn an_update_that_another_party_ran_first_still_lands() {
    let mut setup = setup(UPDATED_EPOCH + 1).unwrap();
    let plan = plan_update(&setup).unwrap();
    run_update(&mut setup).unwrap();
    let supply = u64_at(&setup.svm, &POOL, POOL_TOKEN_SUPPLY);

    intents_program_testing::send(&mut setup.svm, &plan, &[&setup.fee_payer]).map_err(debug).unwrap();

    assert_eq!(u64_at(&setup.svm, &POOL, POOL_TOKEN_SUPPLY), supply);
}
