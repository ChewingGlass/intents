//! Devnet's Jito pool at one slot in LiteSVM, over the mainnet SPL stake pool program, with the
//! planner against the deposit and the update actions. The pool was updated in epoch
//! `UPDATED_EPOCH`. A test sets the clock to that epoch for a current pool, and to a later epoch for a
//! pool whose update is due.
#![allow(dead_code, reason = "each test file uses its own part of the support")]

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use solana_address::Address;
use solana_clock::Clock;

use intents_planner::{Plan, PlanError};
use intents_program_testing::{built, fixture_program, load_fixture_accounts, prepare, send, Documents};

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../../../target/deploy/stake_builder.so");
const POOL_ACCOUNTS: &str = include_str!("../../fixtures/pool-accounts.json");
const DEPOSIT_INTERFACE: &str =
    include_str!("../../../../../definitions/solana.org/compiled/interfaces/stake/liquid.json");
const DEPOSIT: &str =
    include_str!("../../../../../definitions/solana.org/compiled/implementations/splStakePool/liquid.json");
const UPDATE_INTERFACE: &str =
    include_str!("../../../../../definitions/solana.org/compiled/interfaces/stake/liquid/update.json");
const UPDATE: &str =
    include_str!("../../../../../definitions/solana.org/compiled/implementations/splStakePool/liquid/update.json");

const STAKE: Address = Address::from_str_const("Stake11111111111111111111111111111111111111");
pub const STAKE_POOL_PROGRAM: Address = Address::from_str_const("SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy");
pub const POOL: Address = Address::from_str_const("Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb");
pub const VALIDATOR_LIST: Address = Address::from_str_const("nZ5vUrsJjHcvkJsfKP1b1RgSEZUMJmwFpk7NksTeX5A");
const POOL_MINT: Address = Address::from_str_const("J1toso1uCk3RLmjorhTtrVwY9HJ7X8V9yYac6Y7kGCPn");
const TOKEN: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
pub const ASSOCIATED_TOKEN: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
pub const UPDATED_EPOCH: u64 = 1226;
pub const VALIDATORS: usize = 18;
pub const SOL: u64 = 1_000_000_000;
pub const AMOUNT: u64 = SOL.div_euclid(1000);

/// Offsets in `StakePool` and `ValidatorList`.
const TOTAL_LAMPORTS: usize = 258;
pub const POOL_TOKEN_SUPPLY: usize = 266;
pub const LAST_UPDATE_EPOCH: usize = 274;
const LIST_LEN: usize = 5;
const LIST_HEADER: usize = 9;
const ENTRY: usize = 73;
const TRANSIENT_SEED: usize = 24;
const VALIDATOR_SEED: usize = 36;
const VOTE: usize = 41;
const TOKEN_AMOUNT: usize = 64;

pub const UPDATE_VALIDATOR_LIST_BALANCE: u8 = 6;
pub const UPDATE_STAKE_POOL_BALANCE: u8 = 7;
pub const CLEANUP_REMOVED_VALIDATOR_ENTRIES: u8 = 8;
pub const DEPOSIT_SOL: u8 = 14;

pub struct Setup {
    pub svm: LiteSVM,
    pub fee_payer: Keypair,
    pub owner: Keypair,
}

pub fn setup(epoch: u64) -> Result<Setup, String> {
    let mut svm = intents_program_testing::svm()?;
    svm.add_program(stake_builder::id(), BUILDER_PROGRAM).map_err(debug)?;
    svm.add_program(STAKE, &fixture_program(env!("CARGO_MANIFEST_DIR"), "stake.so")?).map_err(debug)?;
    let stake_pool = fixture_program(env!("CARGO_MANIFEST_DIR"), "stake_pool.so")?;
    svm.add_program(STAKE_POOL_PROGRAM, &stake_pool).map_err(debug)?;
    load_fixture_accounts(&mut svm, POOL_ACCOUNTS)?;
    let (fee_payer, owner) = (Keypair::new(), Keypair::new());

    for wallet in [&fee_payer, &owner] {
        svm.airdrop(&wallet.pubkey(), SOL).map_err(|failed| format!("{:?}", failed.err))?;
    }

    let mut setup = Setup { svm, fee_payer, owner };
    at_epoch(&mut setup, epoch);

    Ok(setup)
}

pub fn at_epoch(setup: &mut Setup, epoch: u64) {
    let mut clock: Clock = setup.svm.get_sysvar();
    clock.epoch = epoch;
    setup.svm.set_sysvar(&clock);
}

pub fn u64_at(svm: &LiteSVM, address: &Address, offset: usize) -> Option<u64> {
    let account = svm.get_account(address)?;

    account.data.get(offset..).and_then(|bytes| bytes.first_chunk::<8>()).copied().map(u64::from_le_bytes)
}

/// What `splStakePool.liquid.quote` reads for `AMOUNT`, less 100 bps.
pub fn quote(svm: &LiteSVM) -> Option<u64> {
    let supply = u128::from(u64_at(svm, &POOL, POOL_TOKEN_SUPPLY)?);
    let total = u128::from(u64_at(svm, &POOL, TOTAL_LAMPORTS)?);
    let tokens = u128::from(AMOUNT).checked_mul(supply)?.checked_div(total)?;

    u64::try_from(tokens.checked_mul(9_900)?.checked_div(10_000)?).ok()
}

pub fn deposit_documents(setup: &Setup, amount: u64, min_out: u64) -> Result<Documents, String> {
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

    Documents::compile(&[DEPOSIT_INTERFACE], &[DEPOSIT], &intent, &setup.fee_payer.pubkey()).map(Documents::built_only)
}

pub fn update_documents(setup: &Setup) -> Result<Documents, String> {
    let intent = format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "solana.org/stake.liquid.update@^1",
  "implementation": "solana.org/splStakePool.liquid.update@^1",
  "inputs": {{ "owner": "{}", "pool": "{POOL}" }}
}}"#,
        setup.owner.pubkey(),
    );

    Documents::compile(&[UPDATE_INTERFACE], &[UPDATE], &intent, &setup.fee_payer.pubkey()).map(Documents::built_only)
}

pub fn plan_deposit(setup: &Setup) -> Result<Plan, PlanError> {
    let min_out = quote(&setup.svm).unwrap_or_default();
    let documents = deposit_documents(setup, AMOUNT, min_out).map_err(|_| PlanError::NoIntents)?;

    prepare(&setup.svm, &documents)
}

pub fn plan_update(setup: &Setup) -> Result<Plan, PlanError> {
    prepare(&setup.svm, &update_documents(setup).map_err(|_| PlanError::NoIntents)?)
}

/// Plans and lands one update text, and answers its calls. The update names no account of the
/// owner, so only the fee payer signs its built instructions.
pub fn run_update(setup: &mut Setup) -> Result<Vec<(Address, u8)>, String> {
    let plan = plan_update(setup).map_err(debug)?;
    send(&mut setup.svm, &plan, &[&setup.fee_payer]).map_err(debug)?;
    setup.svm.expire_blockhash();

    Ok(calls(&plan))
}

/// Each built instruction's program and its first data byte.
pub fn calls(plan: &Plan) -> Vec<(Address, u8)> {
    built(plan)
        .iter()
        .map(|instruction| {
            let program = Address::new_from_array(instruction.program.0);
            (program, instruction.data.first().copied().unwrap_or_default())
        })
        .collect()
}

pub fn owner_pool_tokens(setup: &Setup) -> Option<u64> {
    let owner = setup.owner.pubkey();
    let seeds = [owner.as_ref(), TOKEN.as_ref(), POOL_MINT.as_ref()];
    let (account, _) = Address::find_program_address(&seeds, &ASSOCIATED_TOKEN);

    u64_at(&setup.svm, &account, TOKEN_AMOUNT)
}

pub fn deposit_calls() -> Vec<(Address, u8)> {
    vec![(ASSOCIATED_TOKEN, 1), (STAKE_POOL_PROGRAM, DEPOSIT_SOL)]
}

/// The calls of an update of `validators` validators, with the balance when `balance` holds.
pub fn update_calls(validators: usize, balance: bool) -> Vec<(Address, u8)> {
    let list = vec![(STAKE_POOL_PROGRAM, UPDATE_VALIDATOR_LIST_BALANCE); validators.div_ceil(5)];
    let rest =
        [(STAKE_POOL_PROGRAM, UPDATE_STAKE_POOL_BALANCE), (STAKE_POOL_PROGRAM, CLEANUP_REMOVED_VALIDATOR_ENTRIES)];

    list.into_iter().chain(rest.into_iter().filter(|_| balance)).collect()
}

/// Sets the pool's list to `count` validators. A shorter list drops the last ones. A longer one adds
/// validators with new vote addresses, each with a stake account that holds the first validator's
/// stake.
pub fn with_validators(svm: &mut LiteSVM, count: usize) -> Result<(), String> {
    let mut list = svm.get_account(&VALIDATOR_LIST).ok_or("no validator list")?;
    let first = list.data.get(LIST_HEADER..LIST_HEADER + ENTRY).ok_or("no first validator")?.to_vec();
    let stake = svm.get_account(&validator_stake(&first)?).ok_or("no stake account of the first validator")?;
    let added = (VALIDATORS..count).map(|_| new_entry(&first)).collect::<Result<Vec<_>, _>>()?;

    for entry in &added {
        svm.set_account(validator_stake(entry)?, stake.clone()).map_err(debug)?;
    }

    let start = LIST_HEADER + VALIDATORS * ENTRY;
    let end = added.iter().map(Vec::len).try_fold(start, usize::checked_add).ok_or("the list overflows")?;
    list.data.resize(list.data.len().max(end), 0);
    list.data.get_mut(start..end).ok_or("no room in the list")?.copy_from_slice(&added.concat());
    let len = u32::try_from(count).map_err(debug)?;
    list.data.get_mut(LIST_LEN..LIST_LEN + 4).ok_or("no list length")?.copy_from_slice(&len.to_le_bytes());

    svm.set_account(VALIDATOR_LIST, list).map_err(debug)
}

/// A copy of `first` with a new vote address and no seed suffixes.
fn new_entry(first: &[u8]) -> Result<Vec<u8>, String> {
    let mut entry = first.to_vec();
    entry.get_mut(TRANSIENT_SEED..TRANSIENT_SEED + 8).ok_or("no transient seed")?.fill(0);
    entry.get_mut(VALIDATOR_SEED..VALIDATOR_SEED + 4).ok_or("no validator seed")?.fill(0);
    entry.get_mut(VOTE..VOTE + 32).ok_or("no vote address")?.copy_from_slice(Address::new_unique().as_ref());

    Ok(entry)
}

/// The validator stake account of a list entry.
fn validator_stake(entry: &[u8]) -> Result<Address, String> {
    let vote = entry.get(VOTE..VOTE + 32).ok_or("no vote address")?;
    let seed = entry.get(VALIDATOR_SEED..VALIDATOR_SEED + 4).ok_or("no validator seed")?;
    let seeds: Vec<&[u8]> = [vote, POOL.as_ref()].into_iter().chain((seed != [0; 4]).then_some(seed)).collect();

    Ok(Address::find_program_address(&seeds, &STAKE_POOL_PROGRAM).0)
}

pub fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}
