//! `stakeProgram.withdraw` over the mainnet Stake program in LiteSVM: the withdrawal of the balance
//! that `stakeProgram.withdraw.quote` reads, the refusals of stake that is not inactive, and the
//! status that `stakeProgram.list` gives a delegation in each epoch of its life.

mod support;

use anchor_v2_testing::Signer;
use solana_address::Address;
use solana_clock::Clock;
use solana_stake_history::{StakeHistory, StakeHistoryEntry};

use intents_program_testing::{prepare, read, send, Documents};
use support::{debug, delegate, list, setup, stake_address, Setup, AMOUNT, SOL};

macro_rules! definition {
    ($path:literal) => {
        include_str!(concat!("../../../../definitions/chewing.glass/", $path, ".json"))
    };
}

const DEACTIVATE: [&str; 2] =
    [definition!("interfaces/stake/deactivate"), definition!("implementations/stakeProgram/deactivate")];
const WITHDRAW: [&str; 2] =
    [definition!("interfaces/stake/withdraw"), definition!("implementations/stakeProgram/withdraw")];
const QUOTE: [&str; 2] =
    [definition!("interfaces/stake/withdraw/quote"), definition!("implementations/stakeProgram/withdraw/quote")];

fn compile(
    setup: &Setup,
    [interface, implementation]: [&str; 2],
    action: &str,
    inputs: &str,
) -> Result<Documents, String> {
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/stake.{action}@^1",
  "implementation": "chewing.glass/stakeProgram.{action}@^1", "inputs": {inputs} }}"#
    );

    Documents::compile(&[interface], &[implementation], &intent, &setup.fee_payer.pubkey())
}

fn deactivate(setup: &mut Setup, stake: &Address) -> Result<(), String> {
    let inputs = format!(r#"{{ "owner": "{}", "stakeAccount": "{stake}" }}"#, setup.owner.pubkey());
    let documents = compile(setup, DEACTIVATE, "deactivate", &inputs)?;

    submit(setup, documents)
}

/// Withdraws the balance that the quote reads.
fn withdraw(setup: &mut Setup, stake: &Address) -> Result<(), String> {
    let quote = compile(setup, QUOTE, "withdraw.quote", &format!(r#"{{ "stakeAccount": "{stake}" }}"#))?;
    let outputs = read(&setup.svm, &quote)?.result.outputs;
    let amount = u64::from_le_bytes(outputs.try_into().map_err(debug)?);
    let inputs =
        format!(r#"{{ "owner": "{}", "stakeAccount": "{stake}", "amount": "{amount}" }}"#, setup.owner.pubkey());
    let documents = compile(setup, WITHDRAW, "withdraw", &inputs)?;

    submit(setup, documents)
}

fn submit(setup: &mut Setup, documents: Documents) -> Result<(), String> {
    let plan = prepare(&setup.svm, &documents.built_only()).map_err(debug)?;
    send(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).map_err(debug)?;
    setup.svm.expire_blockhash();

    Ok(())
}

/// Moves the clock to the next epoch. `ended` is the cluster's stake in the epoch that ends.
fn next_epoch(setup: &mut Setup, ended: StakeHistoryEntry) -> Result<(), String> {
    let mut clock: Clock = setup.svm.get_sysvar();
    let mut history: StakeHistory = setup.svm.get_sysvar();
    history.add(clock.epoch, ended);
    clock.epoch = clock.epoch.checked_add(1).ok_or("the clock has no next epoch")?;

    setup.svm.set_sysvar(&history);
    setup.svm.set_sysvar(&clock);

    Ok(())
}

/// A cluster large enough to activate or deactivate `AMOUNT` in one epoch.
fn large_cluster() -> StakeHistoryEntry {
    StakeHistoryEntry { effective: 1_000 * AMOUNT, activating: AMOUNT, deactivating: AMOUNT }
}

/// A cluster that can deactivate 9% of `AMOUNT` in one epoch.
fn small_cluster() -> StakeHistoryEntry {
    StakeHistoryEntry { effective: AMOUNT, activating: 0, deactivating: AMOUNT }
}

struct Delegation {
    setup: Setup,
    stake: Address,
}

/// A stake account that activates.
fn new_delegation() -> Result<Delegation, String> {
    let mut setup = setup()?;
    let stake = stake_address(&setup.owner.pubkey(), 0).ok_or("the stake account has no address")?;
    delegate(&mut setup, AMOUNT)?;

    Ok(Delegation { setup, stake })
}

fn active_delegation() -> Result<Delegation, String> {
    let mut delegation = new_delegation()?;
    next_epoch(&mut delegation.setup, large_cluster())?;

    Ok(delegation)
}

fn has_status(setup: &Setup, status: &str) -> Result<bool, String> {
    let length = u32::try_from(status.len()).map_err(debug)?;
    let text = [&length.to_le_bytes(), status.as_bytes()].concat();

    Ok(list(setup)?.ends_with(&text))
}

#[test]
fn a_withdrawal_empties_an_inactive_stake_account_and_frees_its_seed() {
    let Delegation { mut setup, stake } = active_delegation().unwrap();
    deactivate(&mut setup, &stake).unwrap();
    next_epoch(&mut setup, large_cluster()).unwrap();
    let held = setup.svm.get_balance(&stake).unwrap();

    withdraw(&mut setup, &stake).unwrap();

    assert!(held > AMOUNT, "the balance holds the rent reserve");
    assert_eq!(setup.svm.get_balance(&setup.owner.pubkey()), Some(5 * SOL - AMOUNT + held));
    assert_eq!(setup.svm.get_balance(&stake).unwrap_or(0), 0);
    assert_eq!(list(&setup).unwrap(), [0u8; 16]);

    delegate(&mut setup, AMOUNT).unwrap();
    assert!(setup.svm.get_balance(&stake).unwrap() >= AMOUNT, "the next delegation uses the same seed");
}

/// A validator can pay tips into the stake account, and they are not part of the delegation.
#[test]
fn a_withdrawal_includes_lamports_that_others_sent() {
    let Delegation { mut setup, stake } = active_delegation().unwrap();
    deactivate(&mut setup, &stake).unwrap();
    setup.svm.airdrop(&stake, SOL).unwrap();
    next_epoch(&mut setup, large_cluster()).unwrap();

    withdraw(&mut setup, &stake).unwrap();

    assert_eq!(setup.svm.get_balance(&stake).unwrap_or(0), 0);
    assert!(setup.svm.get_balance(&setup.owner.pubkey()).unwrap() > 6 * SOL);
}

#[test]
fn the_stake_program_refuses_stake_that_is_not_inactive() {
    let Delegation { mut setup, stake } = active_delegation().unwrap();
    assert!(withdraw(&mut setup, &stake).is_err_and(|refused| refused.contains("InsufficientFunds")));

    deactivate(&mut setup, &stake).unwrap();
    assert!(withdraw(&mut setup, &stake).is_err_and(|refused| refused.contains("InsufficientFunds")));
}

#[test]
fn the_list_states_the_status_of_each_epoch() {
    let Delegation { mut setup, stake } = active_delegation().unwrap();
    assert!(has_status(&setup, "active").unwrap());

    deactivate(&mut setup, &stake).unwrap();
    assert!(has_status(&setup, "deactivating").unwrap());

    next_epoch(&mut setup, small_cluster()).unwrap();
    assert!(has_status(&setup, "deactivating").unwrap(), "a small cluster deactivates the stake over several epochs");
    assert!(withdraw(&mut setup, &stake).is_err());

    next_epoch(&mut setup, large_cluster()).unwrap();
    assert!(has_status(&setup, "inactive").unwrap());
}

/// A stake that the owner deactivates in the epoch of its delegation never becomes active.
#[test]
fn a_stake_that_never_activated_is_inactive_at_once() {
    let Delegation { mut setup, stake } = new_delegation().unwrap();
    assert!(has_status(&setup, "activating").unwrap());

    deactivate(&mut setup, &stake).unwrap();

    assert!(has_status(&setup, "inactive").unwrap());
    withdraw(&mut setup, &stake).unwrap();
}
