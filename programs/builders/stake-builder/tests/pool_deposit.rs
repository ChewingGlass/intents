//! The planner against `build_pool_deposit_v1`. A pool of at most 12 validators runs its due
//! update inside the deposit. A longer one refuses the deposit and names the update action.

mod pool;

use intents_builder::refusal::common::Common;
use intents_builder::refusal::Refuses as _;
use intents_planner::{PlanError, RunFirstAction, RunFirstInput};
use intents_program_testing::{prepare, send, v1_size};
use stake_builder::refusal::Refusal;

use pool::*;

/// The plan's numbers, which `cargo test -- --nocapture` prints.
#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn report(name: &str, plan: &intents_planner::Plan) -> Result<(), String> {
    let accounts = plan.transaction.accounts().len();
    let size = v1_size(&plan.transaction)?;
    let instructions = plan.transaction.instructions.len();
    let units = plan.units_consumed;
    println!("{name}: {instructions} instructions, {accounts} accounts, {size} bytes, {units} compute units");

    Ok(())
}

fn update_first(times: u8) -> PlanError {
    let refusal = Refusal::PoolUpdateDue.text();
    let action = RunFirstAction {
        interface: "solana.org/stake.liquid.update@^1".to_owned(),
        inputs: vec![("pool".to_owned(), RunFirstInput::Address(intents_spec::Address(POOL.to_bytes())))],
        times,
    };

    PlanError::RunFirst { code: refusal.code.into(), message: refusal.message.into(), action: Box::new(action) }
}

#[test]
fn a_small_pool_runs_its_due_update_before_the_deposit() {
    let mut setup = setup(UPDATED_EPOCH + 1).unwrap();
    with_validators(&mut setup.svm, 10).unwrap();
    let plan = plan_deposit(&setup).unwrap();
    report("due update of 10 validators", &plan).unwrap();

    let expected: Vec<_> = update_calls(10, true).into_iter().chain(deposit_calls()).collect();
    assert_eq!(calls(&plan), expected);

    let min_out = quote(&setup.svm).unwrap();
    send(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).map_err(debug).unwrap();

    assert_eq!(u64_at(&setup.svm, &POOL, LAST_UPDATE_EPOCH), Some(UPDATED_EPOCH + 1));
    assert!(owner_pool_tokens(&setup).unwrap() >= min_out);
    assert_eq!(setup.svm.get_balance(&anchor_v2_testing::Signer::pubkey(&setup.owner)), Some(SOL - AMOUNT));
}

#[test]
fn a_current_pool_takes_the_deposit_alone() {
    let mut setup = setup(UPDATED_EPOCH).unwrap();
    let plan = plan_deposit(&setup).unwrap();
    report("current pool", &plan).unwrap();

    assert_eq!(calls(&plan), deposit_calls());

    let min_out = quote(&setup.svm).unwrap();
    send(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).map_err(debug).unwrap();

    assert!(owner_pool_tokens(&setup).unwrap() >= min_out);
}

/// Devnet's Jito pool has 18 validators, more than the deposit's text holds with the update. Its
/// update takes two texts of at most 16 validators.
#[test]
fn a_long_due_update_is_refused_with_the_update_action() {
    let setup = setup(UPDATED_EPOCH + 1).unwrap();

    assert_eq!(plan_deposit(&setup).err(), Some(update_first(2)));
}

/// The refusal names the update once for each text that the list takes.
#[test]
fn the_refusal_counts_the_update_texts() {
    let mut setup = setup(UPDATED_EPOCH + 1).unwrap();
    with_validators(&mut setup.svm, 40).unwrap();

    assert_eq!(plan_deposit(&setup).err(), Some(update_first(3)));
}

/// After the update action lands, the deposit runs alone.
#[test]
fn the_deposit_runs_alone_after_the_update_action() {
    let mut setup = setup(UPDATED_EPOCH + 1).unwrap();
    run_update(&mut setup).unwrap();
    assert_eq!(plan_deposit(&setup).err(), Some(update_first(1)));
    run_update(&mut setup).unwrap();

    let plan = plan_deposit(&setup).unwrap();
    assert_eq!(calls(&plan), deposit_calls());

    let min_out = quote(&setup.svm).unwrap();
    send(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).map_err(debug).unwrap();
    assert!(owner_pool_tokens(&setup).unwrap() >= min_out);
}

/// Another transaction runs the update between the plan and the deposit. The plan still lands,
/// because the stake pool program accepts the update again.
#[test]
fn an_update_that_already_ran_does_not_fail_the_plan() {
    let mut setup = setup(UPDATED_EPOCH + 1).unwrap();
    with_validators(&mut setup.svm, 10).unwrap();
    let plan = plan_deposit(&setup).unwrap();
    run_update(&mut setup).unwrap();

    send(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).map_err(debug).unwrap();

    assert!(owner_pool_tokens(&setup).unwrap() > 0);
}

#[test]
fn a_zero_amount_is_refused() {
    let setup = setup(UPDATED_EPOCH).unwrap();

    let result = prepare(&setup.svm, &deposit_documents(&setup, 0, 0).unwrap());

    let refusal = Refusal::Common(Common::ZeroAmount);
    let expected = PlanError::Refused { code: refusal.text().code.into(), message: refusal.text().message.into() };
    assert_eq!(result.err(), Some(expected));
}
