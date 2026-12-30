//! Vector texts that stake in devnet's Jito pool when the pool's epoch update is due. The deposit's
//! text cannot hold the update of 18 validators, so the builder refuses it and names the update
//! action (`solana.org/stake.liquid.update`) twice. Each update is a text of its own, of at most 16
//! validators, and the deposit then runs alone.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::print_stdout,
    reason = "the helpers panic like the tests that call them, and the tests print what they measure"
)]

use intents_program_testing::load_fixture_accounts;
use solana_clock::Clock;

use super::*;
use crate::chained_flows::{JITO_POOL, JITO_SOL, STAKE, STAKE_BUILDER, STAKE_POOL};
use crate::fixture::Organization;
use crate::intents::publish_pair;

const INTERFACE: &str = include_str!("../../../../../../definitions/solana.org/compiled/interfaces/stake/liquid.json");
const IMPLEMENTATION: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/splStakePool/liquid.json");
const UPDATE_INTERFACE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/interfaces/stake/liquid/update.json");
const UPDATE: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/splStakePool/liquid/update.json");
const POOL_ACCOUNTS: &str = include_str!("../../../../../builders/stake-builder/fixtures/pool-accounts.json");
const SPL_STAKE_POOL: Address = Address::from_str_const("SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy");
const POOL: Address = Address::from_str_const(JITO_POOL);
const VALIDATOR_LIST: Address = Address::from_str_const("nZ5vUrsJjHcvkJsfKP1b1RgSEZUMJmwFpk7NksTeX5A");
/// The epoch of the pool fixture's last update.
const UPDATED_EPOCH: u64 = 1_226;
const LAST_UPDATE_EPOCH: usize = 274;
const VALIDATORS: usize = 18;
/// 0.001 SOL.
const AMOUNT: u64 = 1_000_000;

struct Staking {
    setup: Setup,
    update: Published,
}

fn staking(epoch: u64) -> Staking {
    let mut setup = Setup::for_definition(INTERFACE, IMPLEMENTATION).unwrap();
    for program in [STAKE_BUILDER, STAKE_POOL, STAKE] {
        program.add(&mut setup.svm).unwrap();
    }

    load_fixture_accounts(&mut setup.svm, POOL_ACCOUNTS).unwrap();
    setup.svm.airdrop(&setup.wallet.system_address(), SOL).unwrap();
    at_epoch(&mut setup, epoch);
    let core = &setup.published.organization;
    let organization =
        Organization { name: core.name.clone(), address: core.address, authority: core.authority.insecure_clone() };
    let update = publish_pair(&mut setup.svm, organization, UPDATE_INTERFACE, UPDATE, true).unwrap();

    Staking { setup, update }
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

fn update_plan(staking: &Staking) -> Result<Plan, Failure> {
    let owner = staking.setup.wallet.system_address();
    let intent = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/stake.liquid.update@^1",
            "implementation":"solana.org/splStakePool.liquid.update@^1",
            "inputs":{{"owner":"{owner}","pool":"{JITO_POOL}"}}}}"#
    );
    let documents = staking.update.compile(&intent, &staking.setup.payer.pubkey())?;

    staking.setup.planned(&[&documents], None)
}

/// The accounts that the Vector transaction of `plan` names.
fn text_accounts(setup: &Setup, plan: &Plan) -> usize {
    setup.prepare(plan, None).unwrap().inline.transaction.accounts().len()
}

/// Signs `plan` as the owner and lands its Vector transaction, after it checks that the transaction
/// fits a v1 message. Answers the accounts that it names.
fn land(setup: &mut Setup, plan: &Plan) -> usize {
    let vector = setup.prepare(plan, None).unwrap().inline.transaction;
    vector.check_fit().unwrap();
    let instructions = setup.signed(plan, None).unwrap();
    send(&mut setup.svm, &instructions, &[&setup.payer]).unwrap();

    vector.accounts().len()
}

fn last_update_epoch(setup: &Setup) -> u64 {
    let pool = setup.svm.get_account(&POOL).unwrap();

    u64::from_le_bytes(pool.data[LAST_UPDATE_EPOCH..LAST_UPDATE_EPOCH + 8].try_into().unwrap())
}

fn jito_sol(setup: &Setup) -> u64 {
    let account = associated_token_account(&setup.wallet.system_address(), &JITO_SOL);

    token_amount(&setup.svm, &account).unwrap_or_default()
}

/// The validator stake account of a list entry.
fn validator_stake(entry: &[u8]) -> Address {
    let seed = &entry[36..40];
    let seeds: Vec<&[u8]> =
        [&entry[41..73], POOL.as_ref()].into_iter().chain((seed != [0; 4]).then_some(seed)).collect();

    Address::find_program_address(&seeds, &SPL_STAKE_POOL).0
}

/// Sets the pool's list to `count` validators, each new one with a new vote address and the first
/// validator's stake.
fn with_validators(setup: &mut Setup, count: usize) {
    const HEADER: usize = 9;
    const ENTRY: usize = 73;
    let mut list = setup.svm.get_account(&VALIDATOR_LIST).unwrap();
    let first = list.data[HEADER..HEADER + ENTRY].to_vec();
    let stake = setup.svm.get_account(&validator_stake(&first)).unwrap();

    for index in VALIDATORS..count {
        let mut entry = first.clone();
        entry[24..32].fill(0);
        entry[36..40].fill(0);
        entry[41..73].copy_from_slice(Address::new_unique().as_ref());
        setup.svm.set_account(validator_stake(&entry), stake.clone()).unwrap();
        let at = HEADER + index * ENTRY;
        list.data.resize(list.data.len().max(at + ENTRY), 0);
        list.data[at..at + ENTRY].copy_from_slice(&entry);
    }

    list.data[5..9].copy_from_slice(&u32::try_from(count).unwrap().to_le_bytes());
    setup.svm.set_account(VALIDATOR_LIST, list).unwrap();
}

#[test]
fn a_stake_whose_pool_update_does_not_fit_names_the_update_action() {
    let staking = staking(UPDATED_EPOCH + 1);

    let refused = stake_plan(&staking.setup).unwrap_err();

    assert!(refused.error.contains("RunFirst"), "{refused:?}");
    assert!(refused.error.contains("solana.org/stake.liquid.update@^1"), "{refused:?}");
}

#[test]
fn the_update_action_lands_then_the_stake_lands_alone() {
    let mut staking = staking(UPDATED_EPOCH + 1);

    let accounts: Vec<usize> = (0..2)
        .map(|_| {
            let plan = update_plan(&staking).unwrap();
            land(&mut staking.setup, &plan)
        })
        .collect();
    println!("update texts of {VALIDATORS} validators: {accounts:?} accounts");
    assert_eq!(last_update_epoch(&staking.setup), UPDATED_EPOCH + 1);

    let stake = stake_plan(&staking.setup).unwrap();
    let stake_accounts = land(&mut staking.setup, &stake);
    println!("stake text after the update: {stake_accounts} accounts");
    assert!(jito_sol(&staking.setup) > 0);
}

/// A pool whose update ran in this epoch refuses the action before the owner signs.
#[test]
fn the_update_of_a_current_pool_is_refused_before_it_is_signed() {
    let staking = staking(UPDATED_EPOCH);

    let refused = update_plan(&staking).unwrap_err();

    assert!(refused.error.contains("poolCurrent"), "{refused:?}");
}

/// 40 validators take three update texts, of 16, 16 and 8 validators. A text of 16 validators with
/// the balance names at most 60 accounts.
#[test]
fn a_long_list_updates_in_three_texts() {
    let mut staking = staking(UPDATED_EPOCH + 1);
    with_validators(&mut staking.setup, 16);
    let full = update_plan(&staking).unwrap();
    let full_accounts = text_accounts(&staking.setup, &full);
    println!("update text of 16 validators with the balance: {full_accounts} accounts");
    assert!(full_accounts <= 60);

    with_validators(&mut staking.setup, 40);

    let accounts: Vec<usize> = (0..3)
        .map(|_| {
            let plan = update_plan(&staking).unwrap();
            land(&mut staking.setup, &plan)
        })
        .collect();
    println!("update texts of 40 validators: {accounts:?} accounts");

    assert_eq!(last_update_epoch(&staking.setup), UPDATED_EPOCH + 1);
    assert!(update_plan(&staking).is_err());
    let stake = stake_plan(&staking.setup).unwrap();
    land(&mut staking.setup, &stake);
    assert!(jito_sol(&staking.setup) > 0);
}

/// A new epoch starts after the update and the stake's plan. The rebuild at `execute` finds the
/// update due again, and the builder refuses (`BuildError::Refused`) before the stake pool program
/// refuses the deposit.
#[test]
fn a_new_epoch_before_the_stake_lands_is_refused() {
    let mut staking = staking(UPDATED_EPOCH + 1);
    with_validators(&mut staking.setup, 16);
    let update = update_plan(&staking).unwrap();
    land(&mut staking.setup, &update);
    let stake = stake_plan(&staking.setup).unwrap();
    let instructions = staking.setup.signed(&stake, None).unwrap();

    at_epoch(&mut staking.setup, UPDATED_EPOCH + 2);
    let failed = send(&mut staking.setup.svm, &instructions, &[&staking.setup.payer]).unwrap_err();

    let refused = "Program StakvrG4XjXkQ9GQYVstZNXQ6fA3eHtJQ4CrrfmzjiA failed: custom program error: 0x5d1b0005";
    assert!(failed.logs.iter().any(|line| line == refused), "{:#?}", failed.logs);
    assert_eq!(jito_sol(&staking.setup), 0);
}
