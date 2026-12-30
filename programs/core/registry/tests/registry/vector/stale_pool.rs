//! A Vector text that stakes in devnet's Jito pool when the pool's epoch update is due. The update
//! names two stake accounts for each of the 18 validators, so the text with the update passes the
//! 64 accounts of a v1 message. The service then sends the update first
//! (`intents_stake_pool::epoch_update`), and the text only deposits.
#![allow(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "the helpers panic like the tests that call them"
)]

use intents_planner::{Limit, PlanError};
use intents_program_testing::load_fixture_accounts;
use solana_clock::Clock;

use super::*;
use crate::chained_flows::{JITO_POOL, JITO_SOL, STAKE, STAKE_BUILDER, STAKE_POOL};

const INTERFACE: &str = include_str!("../../../../../../definitions/solana.org/compiled/interfaces/stake/liquid.json");
const IMPLEMENTATION: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/splStakePool/liquid.json");
const POOL_ACCOUNTS: &str = include_str!("../../../../../builders/stake-builder/fixtures/pool-accounts.json");
/// The epoch of the pool fixture's last update.
const UPDATED_EPOCH: u64 = 1_226;
/// 0.001 SOL.
const AMOUNT: u64 = 1_000_000;

fn staking(epoch: u64) -> Setup {
    let mut setup = Setup::for_definition(INTERFACE, IMPLEMENTATION).unwrap();
    for program in [STAKE_BUILDER, STAKE_POOL, STAKE] {
        program.add(&mut setup.svm).unwrap();
    }

    load_fixture_accounts(&mut setup.svm, POOL_ACCOUNTS).unwrap();
    setup.svm.airdrop(&setup.wallet.system_address(), SOL).unwrap();
    at_epoch(&mut setup, epoch);

    setup
}

fn at_epoch(setup: &mut Setup, epoch: u64) {
    let mut clock: Clock = setup.svm.get_sysvar();
    clock.epoch = epoch;
    setup.svm.set_sysvar(&clock);
}

fn stake_plan(setup: &Setup) -> Result<Plan, Failure> {
    let owner = setup.wallet.system_address();
    let intent = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/stake.liquid@^2",
            "implementation":"solana.org/splStakePool.liquid@^2",
            "inputs":{{"owner":"{owner}","pool":"{JITO_POOL}","amount":"{AMOUNT}","minOut":"1"}}}}"#
    );
    let documents = setup.published.compile(&intent, &setup.payer.pubkey())?;

    setup.planned(&[&documents], None)
}

/// Lands the pool's update in the transactions that the service sends before the text, paid by
/// the fee payer.
fn update_pool(setup: &mut Setup) -> usize {
    let pool = Address::from_str_const(JITO_POOL);
    let pool_data = setup.svm.get_account(&pool).unwrap().data;
    let list = intents_stake_pool::validator_list_address(&pool_data).unwrap();
    let list_data = setup.svm.get_account(&Address::new_from_array(list.0)).unwrap().data;
    let accounts =
        intents_stake_pool::PoolAccounts { address: spec_address(&pool), pool: &pool_data, validator_list: &list_data };
    let transactions = intents_stake_pool::epoch_update(&accounts, spec_address(&setup.payer.pubkey())).unwrap();

    for transaction in &transactions {
        let instructions: Vec<Instruction> =
            transaction.instructions.iter().map(intents_message::solana_instruction).collect();
        send(&mut setup.svm, &instructions, &[&setup.payer]).unwrap();
    }

    transactions.len()
}

fn jito_sol(setup: &Setup) -> u64 {
    let account = associated_token_account(&setup.wallet.system_address(), &JITO_SOL);

    token_amount(&setup.svm, &account).unwrap_or_default()
}

#[test]
fn a_due_update_passes_the_accounts_of_a_vector_transaction() {
    let setup = staking(UPDATED_EPOCH + 1);
    let plan = stake_plan(&setup).unwrap();

    let vector = setup.prepare(&plan, None).unwrap().inline.transaction;

    let refused = vector.check_fit().err();
    println!("deposit with the update: {:?}", refused);
    assert!(
        matches!(refused, Some(PlanError::DoesNotFit { limit: Limit::Accounts, used, max: 64 }) if used > 64),
        "{refused:?}"
    );
}

#[test]
fn the_text_after_the_update_only_deposits_and_lands() {
    let mut setup = staking(UPDATED_EPOCH + 1);
    assert_eq!(update_pool(&mut setup), 1);

    let plan = stake_plan(&setup).unwrap();
    let vector = setup.prepare(&plan, None).unwrap().inline.transaction;
    vector.check_fit().unwrap();
    println!("deposit after the update: {} accounts", vector.accounts().len());

    let instructions = setup.signed(&plan, None).unwrap();
    send(&mut setup.svm, &instructions, &[&setup.payer]).unwrap();
    assert!(jito_sol(&setup) > 0);
}

/// Another party ran the update before the service's update lands. Both land, and the text then
/// deposits.
#[test]
fn an_update_that_another_party_ran_first_still_lands() {
    let mut setup = staking(UPDATED_EPOCH + 1);
    update_pool(&mut setup);
    update_pool(&mut setup);

    let plan = stake_plan(&setup).unwrap();
    let instructions = setup.signed(&plan, None).unwrap();
    send(&mut setup.svm, &instructions, &[&setup.payer]).unwrap();
    assert!(jito_sol(&setup) > 0);
}

/// A new epoch starts after the update and the plan. The rebuild at `execute` finds the update due
/// again, and the builder refuses (`poolUpdateDue`, `BuildError::Refused` at `execute`) before the
/// stake pool program refuses the deposit.
#[test]
fn a_new_epoch_before_the_text_lands_is_refused_plainly() {
    let mut setup = staking(UPDATED_EPOCH + 1);
    update_pool(&mut setup);
    let plan = stake_plan(&setup).unwrap();
    let instructions = setup.signed(&plan, None).unwrap();

    at_epoch(&mut setup, UPDATED_EPOCH + 2);
    let failed = send(&mut setup.svm, &instructions, &[&setup.payer]).unwrap_err();

    let refused = "Program StakvrG4XjXkQ9GQYVstZNXQ6fA3eHtJQ4CrrfmzjiA failed: custom program error: 0x5d1b0005";
    assert!(failed.logs.iter().any(|line| line == refused), "{:#?}", failed.logs);
    assert_eq!(jito_sol(&setup), 0);
}
