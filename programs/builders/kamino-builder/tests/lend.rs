//! The planner against `build_lend_deposit_v1` and `build_lend_withdraw_v1` in LiteSVM, over the
//! mainnet USDC reserve of the main Kamino Lend market at one slot: a deposit, a redemption, and
//! refusals, one of them a deposit of SOL. Each plan is sent, signed by the owner.

#[allow(dead_code, reason = "each test file uses part of the shared helpers")]
mod common;

use anchor_v2_testing::{Keypair, Signer};
use intents_planner::{Plan, PlanError};
use intents_program_testing::{
    built, fixture_program, load_fixture_accounts, prepare, read, send, spl_token_account, Documents,
};
use solana_address::Address;

use common::{balance, token_address, Wallets, DEPOSIT_INTERFACE, USDC, WITHDRAW_INTERFACE};
use intents_builder::refusal::Refuses as _;
use kamino_builder::Refusal;

const RESERVE: Address = Address::from_str_const("D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59");
const COLLATERAL_MINT: Address = Address::from_str_const("B8V6WVjPxW1UGwVDfxH2d2r8SyT4cqn7dQRK6XneVa7D");
const KLEND: Address = Address::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
const ASSOCIATED_TOKEN: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../../target/deploy/kamino_builder.so");
const LEND_ACCOUNTS: &str = include_str!("../fixtures/lend-accounts.json");
const DEPOSIT_IMPLEMENTATION: &str =
    include_str!("../../../../definitions/chewing.glass/compiled/implementations/kamino/lend/vault/deposit.json");
const WITHDRAW_IMPLEMENTATION: &str =
    include_str!("../../../../definitions/chewing.glass/compiled/implementations/kamino/lend/vault/withdraw.json");
const POSITION_INTERFACE: &str =
    include_str!("../../../../definitions/solana.org/compiled/interfaces/vault/position.json");
const POSITION_IMPLEMENTATION: &str =
    include_str!("../../../../definitions/chewing.glass/compiled/implementations/kamino/lend/vault/position.json");
const SOL_DEPOSIT_IMPLEMENTATION: &str =
    include_str!("../../../../definitions/chewing.glass/compiled/implementations/kamino/lend/vault/deposit/sol.json");

const UNIT: u64 = 1_000_000;
const SOL: u64 = 1_000_000_000;

struct Setup {
    svm: anchor_v2_testing::litesvm::LiteSVM,
    wallets: Wallets,
}

fn setup(usdc: u64, collateral: u64) -> Result<Setup, String> {
    let debug = |error: &dyn core::fmt::Debug| format!("{error:?}");
    let mut svm = intents_program_testing::svm()?;
    svm.add_program(kamino_builder::id(), BUILDER_PROGRAM).map_err(|error| debug(&error))?;
    svm.add_program(KLEND, &fixture_program(env!("CARGO_MANIFEST_DIR"), "klend.so")?).map_err(|error| debug(&error))?;
    load_fixture_accounts(&mut svm, LEND_ACCOUNTS)?;

    let wallets = Wallets { fee_payer: Keypair::new(), owner: Keypair::new() };
    svm.airdrop(&wallets.fee_payer.pubkey(), SOL).map_err(|failed| debug(&failed.err))?;

    let owner = wallets.owner.pubkey();
    let balances = [(USDC, usdc), (COLLATERAL_MINT, collateral)];

    for (mint, amount) in balances.into_iter().filter(|(_, amount)| *amount > 0) {
        let account = spl_token_account(&mint, &owner, amount);
        svm.set_account(token_address(&owner, &mint)?, account).map_err(|error| debug(&error))?;
    }

    Ok(Setup { svm, wallets })
}

fn documents(wallets: &Wallets, operation: &str, amounts: &str) -> Result<Documents, String> {
    let (interface, implementation) = match operation {
        "deposit" => (DEPOSIT_INTERFACE, DEPOSIT_IMPLEMENTATION),
        _ => (WITHDRAW_INTERFACE, WITHDRAW_IMPLEMENTATION),
    };
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent",
             "interface": "solana.org/vault.{operation}@^1",
             "implementation": "chewing.glass/kamino.lend.vault.{operation}@^1",
             "inputs": {{ "owner": "{}", "vault": "{RESERVE}", "asset": "{USDC}", {amounts} }} }}"#,
        wallets.owner.pubkey(),
    );

    Documents::compile(&[interface], &[implementation], &intent, &wallets.fee_payer.pubkey()).map(Documents::built_only)
}

fn programs(plan: &Plan) -> Vec<String> {
    built(plan).iter().map(|instruction| Address::new_from_array(instruction.program.0).to_string()).collect()
}

fn refused(code: Refusal) -> Option<PlanError> {
    Some(PlanError::Refused { code: code.text().code.into(), message: code.text().message.into() })
}

#[test]
fn deposits_after_a_refresh_and_creates_the_collateral_account() {
    let Setup { mut svm, wallets } = setup(1_000 * UNIT, 0).unwrap();
    let plan =
        prepare(&svm, &documents(&wallets, "deposit", r#""amount": "100000000", "minShares": "1""#).unwrap()).unwrap();

    assert_eq!(programs(&plan), [ASSOCIATED_TOKEN, &KLEND.to_string(), &KLEND.to_string()]);
    assert_eq!(plan.intents[0].outputs, COLLATERAL_MINT.to_bytes());

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    let owner = wallets.owner.pubkey();
    assert_eq!(balance(&svm, &owner, &USDC).unwrap(), 900 * UNIT);
    assert!(balance(&svm, &owner, &COLLATERAL_MINT).unwrap() > 0);
}

#[test]
fn redeems_collateral_into_an_existing_asset_account() {
    let Setup { mut svm, wallets } = setup(1, 100 * UNIT).unwrap();
    let plan =
        prepare(&svm, &documents(&wallets, "withdraw", r#""shares": "100000000", "minAmount": "100000000""#).unwrap())
            .unwrap();

    assert_eq!(programs(&plan), [ASSOCIATED_TOKEN, &KLEND.to_string(), &KLEND.to_string()]);

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    let owner = wallets.owner.pubkey();
    assert_eq!(balance(&svm, &owner, &COLLATERAL_MINT).unwrap(), 0);
    assert!(balance(&svm, &owner, &USDC).unwrap() > 100 * UNIT);
}

#[test]
fn a_deposit_minimum_above_the_estimate_is_refused() {
    let Setup { svm, wallets } = setup(1_000 * UNIT, 0).unwrap();

    let result =
        prepare(&svm, &documents(&wallets, "deposit", r#""amount": "100000000", "minShares": "100000000""#).unwrap());

    assert_eq!(result.err(), refused(Refusal::SharesBelowMinimum));
}

#[test]
fn a_redemption_minimum_above_the_estimate_is_refused() {
    let Setup { svm, wallets } = setup(0, 100 * UNIT).unwrap();

    let result =
        prepare(&svm, &documents(&wallets, "withdraw", r#""shares": "100000000", "minAmount": "200000000""#).unwrap());

    assert_eq!(result.err(), refused(Refusal::AmountBelowMinimum));
}

#[test]
fn a_deposit_of_more_than_the_owner_holds_is_refused() {
    let Setup { svm, wallets } = setup(10 * UNIT, 0).unwrap();

    let result = prepare(&svm, &documents(&wallets, "deposit", r#""amount": "100000000", "minShares": "1""#).unwrap());

    assert_eq!(result.err(), refused(Refusal::InsufficientBalance));
}

#[test]
fn a_sol_deposit_into_a_reserve_of_another_mint_is_refused() {
    let Setup { svm, wallets } = setup(0, 0).unwrap();
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent",
             "interface": "solana.org/vault.deposit@^1",
             "implementation": "chewing.glass/kamino.lend.vault.deposit.sol@^1",
             "inputs": {{ "owner": "{}", "vault": "{RESERVE}", "asset": "11111111111111111111111111111111",
                         "amount": "1000000", "minShares": "1" }} }}"#,
        wallets.owner.pubkey(),
    );
    let documents =
        Documents::compile(&[DEPOSIT_INTERFACE], &[SOL_DEPOSIT_IMPLEMENTATION], &intent, &wallets.fee_payer.pubkey())
            .map(Documents::built_only)
            .unwrap();

    assert_eq!(prepare(&svm, &documents).err(), refused(Refusal::NotWrappedSol));
}

/// The outputs of `kamino.lend.vault.position`: the shares, the assets, the share mint, and the asset.
fn position(setup: &Setup) -> Result<Vec<u8>, String> {
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/vault.position@^1",
             "implementation": "chewing.glass/kamino.lend.vault.position@^1",
             "inputs": {{ "owner": "{}", "vault": "{RESERVE}" }} }}"#,
        setup.wallets.owner.pubkey(),
    );
    let fee_payer = setup.wallets.fee_payer.pubkey();
    let documents = Documents::compile(&[POSITION_INTERFACE], &[POSITION_IMPLEMENTATION], &intent, &fee_payer)?;

    Ok(read(&setup.svm, &documents)?.result.outputs)
}

fn u64_at(outputs: &[u8], offset: usize) -> Option<u64> {
    outputs.get(offset..).and_then(<[u8]>::first_chunk::<8>).copied().map(u64::from_le_bytes)
}

#[test]
fn reads_the_collateral_and_what_it_redeems_for() {
    let setup = setup(0, 100 * UNIT).unwrap();

    let outputs = position(&setup).unwrap();
    let assets = u64_at(&outputs, 8).unwrap();

    assert_eq!(u64_at(&outputs, 0), Some(100 * UNIT));
    assert!(assets > 100 * UNIT, "a collateral token of this reserve redeems for more than one USDC: {assets}");
    assert_eq!(outputs.get(16..48), Some(&COLLATERAL_MINT.to_bytes()[..]));
    assert_eq!(outputs.get(48..80), Some(&USDC.to_bytes()[..]));
}

#[test]
fn an_owner_with_no_collateral_account_holds_nothing() {
    let setup = setup(0, 0).unwrap();

    let outputs = position(&setup).unwrap();

    assert_eq!((u64_at(&outputs, 0), u64_at(&outputs, 8)), (Some(0), Some(0)));
}

/// Changes bytes of an account that the setup holds.
fn write(setup: &mut Setup, address: Address, offset: usize, bytes: &[u8]) -> Result<(), String> {
    let mut account = setup.svm.get_account(&address).ok_or("no account")?;
    let end = offset.checked_add(bytes.len()).ok_or("the offset overflows")?;
    account.data.get_mut(offset..end).ok_or("short data")?.copy_from_slice(bytes);

    setup.svm.set_account(address, account).map_err(|error| format!("{error:?}"))
}

#[test]
fn a_reserve_with_no_supply_redeems_for_nothing() {
    let mut setup = setup(0, 100 * UNIT).unwrap();
    write(&mut setup, RESERVE, 2592, &[0; 8]).unwrap();

    let outputs = position(&setup).unwrap();

    assert_eq!((u64_at(&outputs, 0), u64_at(&outputs, 8)), (Some(100 * UNIT), Some(0)));
}

#[test]
fn the_asset_of_a_wrapped_sol_reserve_is_sol() {
    let mut setup = setup(0, 100 * UNIT).unwrap();
    let wrapped_sol = Address::from_str_const("So11111111111111111111111111111111111111112");
    write(&mut setup, RESERVE, 128, &wrapped_sol.to_bytes()).unwrap();

    assert_eq!(position(&setup).unwrap().get(48..80), Some(&[0; 32][..]));
}

#[test]
fn a_share_account_that_another_authority_owns_has_no_position() {
    let mut setup = setup(0, 100 * UNIT).unwrap();
    let share_account = token_address(&setup.wallets.owner.pubkey(), &COLLATERAL_MINT).unwrap();
    write(&mut setup, share_account, 32, &[7; 32]).unwrap();

    position(&setup).unwrap_err();
}
