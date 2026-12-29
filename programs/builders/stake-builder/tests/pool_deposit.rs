//! The planner against `build_pool_deposit_v1` in LiteSVM, over the mainnet SPL stake pool program
//! and devnet's Jito pool at one slot. The pool was updated in epoch `UPDATED_EPOCH`. A test sets
//! the clock to that epoch for a current pool, and to the next epoch for a pool whose update is due.

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_builder::refusal::common::Common;
use solana_address::Address;
use solana_clock::Clock;

use intents_builder::refusal::Refuses as _;
use intents_planner::{Plan, PlanError};
use intents_program_testing::{
    built, fixture_program, load_fixture_accounts, prepare, send, send_instructions, v1_size, Documents,
};
use stake_builder::refusal::Refusal;

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../../target/deploy/stake_builder.so");
const POOL_ACCOUNTS: &str = include_str!("../fixtures/pool-accounts.json");
const INTERFACE: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/stake/liquid.json");
const IMPLEMENTATION: &str =
    include_str!("../../../../definitions/solana.org/compiled/implementations/splStakePool/liquid.json");

const STAKE: Address = Address::from_str_const("Stake11111111111111111111111111111111111111");
const STAKE_POOL_PROGRAM: Address = Address::from_str_const("SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy");
const POOL: Address = Address::from_str_const("Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb");
const VALIDATOR_LIST: Address = Address::from_str_const("nZ5vUrsJjHcvkJsfKP1b1RgSEZUMJmwFpk7NksTeX5A");
const POOL_MINT: Address = Address::from_str_const("J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn");
const TOKEN: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const ASSOCIATED_TOKEN: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
const UPDATED_EPOCH: u64 = 1226;
const VALIDATORS: usize = 18;
const SOL: u64 = 1_000_000_000;
const AMOUNT: u64 = SOL.div_euclid(1000);

/// Offsets in `StakePool` and `ValidatorList`.
const TOTAL_LAMPORTS: usize = 258;
const POOL_TOKEN_SUPPLY: usize = 266;
const LAST_UPDATE_EPOCH: usize = 274;
const LIST_LEN: usize = 5;
const LIST_HEADER: usize = 9;
const ENTRY: usize = 73;
const TOKEN_AMOUNT: usize = 64;

const UPDATE_VALIDATOR_LIST_BALANCE: u8 = 6;
const UPDATE_STAKE_POOL_BALANCE: u8 = 7;
const CLEANUP_REMOVED_VALIDATOR_ENTRIES: u8 = 8;
const DEPOSIT_SOL: u8 = 14;

struct Setup {
    svm: LiteSVM,
    fee_payer: Keypair,
    owner: Keypair,
}

fn setup(epoch: u64) -> Result<Setup, String> {
    let mut svm = intents_program_testing::svm()?;
    svm.add_program(stake_builder::id(), BUILDER_PROGRAM).map_err(debug)?;
    svm.add_program(STAKE, &fixture_program(env!("CARGO_MANIFEST_DIR"), "stake.so")?).map_err(debug)?;
    let stake_pool = fixture_program(env!("CARGO_MANIFEST_DIR"), "stake_pool.so")?;
    svm.add_program(STAKE_POOL_PROGRAM, &stake_pool).map_err(debug)?;
    load_fixture_accounts(&mut svm, POOL_ACCOUNTS)?;

    let mut clock: Clock = svm.get_sysvar();
    clock.epoch = epoch;
    svm.set_sysvar(&clock);

    let (fee_payer, owner) = (Keypair::new(), Keypair::new());

    for wallet in [&fee_payer, &owner] {
        svm.airdrop(&wallet.pubkey(), SOL).map_err(|failed| format!("{:?}", failed.err))?;
    }

    Ok(Setup { svm, fee_payer, owner })
}

fn u64_at(svm: &LiteSVM, address: &Address, offset: usize) -> Option<u64> {
    let account = svm.get_account(address)?;

    account.data.get(offset..).and_then(|bytes| bytes.first_chunk::<8>()).copied().map(u64::from_le_bytes)
}

/// What `splStakePool.liquid.quote` reads for `AMOUNT`, less 100 bps.
fn quote(svm: &LiteSVM) -> Option<u64> {
    let supply = u128::from(u64_at(svm, &POOL, POOL_TOKEN_SUPPLY)?);
    let total = u128::from(u64_at(svm, &POOL, TOTAL_LAMPORTS)?);
    let tokens = u128::from(AMOUNT).checked_mul(supply)?.checked_div(total)?;

    u64::try_from(tokens.checked_mul(9_900)?.checked_div(10_000)?).ok()
}

fn documents(setup: &Setup, amount: u64, min_out: u64) -> Result<Documents, String> {
    let intent = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "solana.org/stake.liquid@^2",
  "implementation": "solana.org/splStakePool.liquid@^2",
  "inputs": {{ "owner": "{}", "pool": "{POOL}", "amount": "{amount}", "minOut": "{min_out}" }}
}}"#,
        setup.owner.pubkey(),
    );

    Documents::compile(&[INTERFACE], &[IMPLEMENTATION], &intent, &setup.fee_payer.pubkey()).map(Documents::built_only)
}

fn plan(setup: &Setup) -> Result<Plan, String> {
    let min_out = quote(&setup.svm).ok_or("the pool has no price")?;

    prepare(&setup.svm, &documents(setup, AMOUNT, min_out)?).map_err(debug)
}

/// Each built instruction's program and its first data byte.
fn calls(plan: &Plan) -> Vec<(Address, u8)> {
    built(plan)
        .iter()
        .map(|instruction| {
            let program = Address::new_from_array(instruction.program.0);
            (program, instruction.data.first().copied().unwrap_or_default())
        })
        .collect()
}

fn owner_pool_tokens(setup: &Setup) -> Option<u64> {
    let owner = setup.owner.pubkey();
    let seeds = [owner.as_ref(), TOKEN.as_ref(), POOL_MINT.as_ref()];
    let (account, _) = Address::find_program_address(&seeds, &ASSOCIATED_TOKEN);

    u64_at(&setup.svm, &account, TOKEN_AMOUNT)
}

fn deposit_calls() -> Vec<(Address, u8)> {
    vec![(ASSOCIATED_TOKEN, 1), (STAKE_POOL_PROGRAM, DEPOSIT_SOL)]
}

/// The plan's numbers, which `cargo test -- --nocapture` prints.
#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn report(name: &str, plan: &Plan) -> Result<(), String> {
    let accounts = plan.transaction.instructions.iter().flat_map(|instruction| &instruction.accounts);
    let mut addresses: Vec<_> = accounts.map(|meta| meta.address).collect();
    addresses.extend(plan.transaction.instructions.iter().map(|instruction| instruction.program));
    addresses.push(plan.transaction.fee_payer);
    addresses.sort_unstable_by_key(|address| address.0);
    addresses.dedup();

    let size = v1_size(&plan.transaction)?;
    let instructions = plan.transaction.instructions.len();
    let units = plan.units_consumed;
    println!("{name}: {instructions} instructions, {} accounts, {size} bytes, {units} compute units", addresses.len());

    Ok(())
}

#[test]
fn a_due_update_runs_before_the_deposit() {
    let mut setup = setup(UPDATED_EPOCH + 1).unwrap();
    let plan = plan(&setup).unwrap();
    report("due update", &plan).unwrap();

    let update = (STAKE_POOL_PROGRAM, UPDATE_VALIDATOR_LIST_BALANCE);
    let expected: Vec<_> = [update; VALIDATORS.div_ceil(5)]
        .into_iter()
        .chain([
            (STAKE_POOL_PROGRAM, UPDATE_STAKE_POOL_BALANCE),
            (STAKE_POOL_PROGRAM, CLEANUP_REMOVED_VALIDATOR_ENTRIES),
        ])
        .chain(deposit_calls())
        .collect();
    assert_eq!(calls(&plan), expected);

    let min_out = quote(&setup.svm).unwrap();
    send(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).map_err(debug).unwrap();

    assert_eq!(u64_at(&setup.svm, &POOL, LAST_UPDATE_EPOCH), Some(UPDATED_EPOCH + 1));
    assert!(owner_pool_tokens(&setup).unwrap() >= min_out);
    assert_eq!(setup.svm.get_balance(&setup.owner.pubkey()), Some(SOL - AMOUNT));
}

#[test]
fn a_current_pool_takes_the_deposit_alone() {
    let mut setup = setup(UPDATED_EPOCH).unwrap();
    let plan = plan(&setup).unwrap();
    report("current pool", &plan).unwrap();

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
    let plan = plan(&setup).unwrap();
    let update: Vec<_> = built(&plan).iter().take(VALIDATORS.div_ceil(5) + 2).cloned().collect();
    send_instructions(&mut setup.svm, &plan.transaction.fee_payer, &update, &[&setup.fee_payer])
        .map_err(debug)
        .unwrap();
    setup.svm.expire_blockhash();

    send(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).map_err(debug).unwrap();

    assert!(owner_pool_tokens(&setup).unwrap() > 0);
}

/// Mainnet Jito's list holds 644 validators. One transaction holds the update of at most 23.
#[test]
fn a_due_update_of_a_long_validator_list_is_refused() {
    let mut setup = setup(UPDATED_EPOCH + 1).unwrap();
    let mut list = setup.svm.get_account(&VALIDATOR_LIST).unwrap();
    let first = list.data[LIST_HEADER..LIST_HEADER + ENTRY].to_vec();
    list.data.extend(std::iter::repeat_n(first, 24 - VALIDATORS).flatten());
    list.data.splice(LIST_LEN..LIST_LEN + 4, 24u32.to_le_bytes());
    setup.svm.set_account(VALIDATOR_LIST, list).unwrap();

    let refusal = Refusal::PoolUpdateTooLarge;
    let expected = PlanError::Refused { code: refusal.text().code.into(), message: refusal.text().message.into() };
    assert_eq!(plan(&setup).err(), Some(debug(expected)));
}

#[test]
fn a_zero_amount_is_refused() {
    let setup = setup(UPDATED_EPOCH).unwrap();

    let result = prepare(&setup.svm, &documents(&setup, 0, 0).unwrap());

    let refusal = Refusal::Common(Common::ZeroAmount);
    let expected = PlanError::Refused { code: refusal.text().code.into(), message: refusal.text().message.into() };
    assert_eq!(result.err(), Some(expected));
}

fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}
