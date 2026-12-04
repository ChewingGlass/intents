//! The planner against `build_lend_deposit_v1` and `build_lend_withdraw_v1` in LiteSVM, over the
//! mainnet SOL reserve of the main Kamino Lend market at one slot: deposits and withdrawals of SOL
//! through a wrapped SOL account, the wrapped SOL path, and refusals. Each plan is sent, signed by
//! the owner, and a separate fee payer pays the fee and the rent.

#[allow(dead_code)]
mod common;

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_planner::{Plan, PlanError};
use sdp_intents_program_testing::{
    built, fixture_program, load_fixture_accounts, prepare, send, spl_token_account, wrapped_sol_account, Documents,
    WRAPPED_SOL,
};
use solana_address::Address;

use common::{balance, token_address, Wallets, DEPOSIT_INTERFACE, WITHDRAW_INTERFACE};
use kamino_builder::Refusal;
use sdp_intents_builder::refusal::Refusal as _;

const RESERVE: Address = Address::from_str_const("d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q");
const COLLATERAL_MINT: Address = Address::from_str_const("2UywZrUdyqs5vDchy7fKQJKau2RVyuzBev2XKGPDSiX1");
const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
const KLEND: Address = Address::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
const ASSOCIATED_TOKEN: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../target/deploy/kamino_builder.so");
const LEND_SOL_ACCOUNTS: &str = include_str!("../fixtures/lend-sol-accounts.json");
const DEPOSIT_IMPLEMENTATION: &str =
    include_str!("../../../definitions/chewing.glass/implementations/kamino/lend/vault/deposit.json");
const WITHDRAW_IMPLEMENTATION: &str =
    include_str!("../../../definitions/chewing.glass/implementations/kamino/lend/vault/withdraw.json");
const SOL_DEPOSIT_IMPLEMENTATION: &str =
    include_str!("../../../definitions/chewing.glass/implementations/kamino/lend/vault/deposit/sol.json");
const SOL_WITHDRAW_IMPLEMENTATION: &str =
    include_str!("../../../definitions/chewing.glass/implementations/kamino/lend/vault/withdraw/sol.json");

const SOL: u64 = 1_000_000_000;
/// Lamports that the owner holds besides its SOL to deposit, for the rent of a wrapped SOL account.
const OWNER_FLOAT: u64 = SOL / 100;

/// What the owner holds before the plan. A zero token amount has no token account.
struct Holdings {
    lamports: u64,
    wrapped_sol: u64,
    collateral: u64,
}

struct Setup {
    svm: anchor_v2_testing::litesvm::LiteSVM,
    wallets: Wallets,
}

fn setup(holdings: Holdings) -> Result<Setup, String> {
    let debug = |error: &dyn core::fmt::Debug| format!("{error:?}");
    let mut svm = sdp_intents_program_testing::svm()?;
    svm.add_program(kamino_builder::id(), BUILDER_PROGRAM).map_err(|error| debug(&error))?;
    svm.add_program(KLEND, &fixture_program(env!("CARGO_MANIFEST_DIR"), "klend.so")?).map_err(|error| debug(&error))?;
    load_fixture_accounts(&mut svm, LEND_SOL_ACCOUNTS)?;

    let wallets = Wallets { fee_payer: Keypair::new(), owner: Keypair::new() };
    let owner = wallets.owner.pubkey();
    svm.airdrop(&wallets.fee_payer.pubkey(), SOL).map_err(|failed| debug(&failed.err))?;

    if holdings.lamports > 0 {
        svm.airdrop(&owner, holdings.lamports).map_err(|failed| debug(&failed.err))?;
    }

    if holdings.wrapped_sol > 0 {
        let account = wrapped_sol_account(&svm, &owner, holdings.wrapped_sol);
        svm.set_account(token_address(&owner, &WRAPPED_SOL)?, account).map_err(|error| debug(&error))?;
    }

    if holdings.collateral > 0 {
        let account = spl_token_account(&COLLATERAL_MINT, &owner, holdings.collateral);
        svm.set_account(token_address(&owner, &COLLATERAL_MINT)?, account).map_err(|error| debug(&error))?;
    }

    Ok(Setup { svm, wallets })
}

/// One intent of `vault.deposit` or `vault.withdraw` for `asset`, through the implementation `id`.
struct Request<'a> {
    interface: &'a str,
    implementation: &'a str,
    id: &'a str,
    asset: &'a str,
    amounts: String,
}

fn documents(wallets: &Wallets, request: &Request<'_>) -> Result<Documents, String> {
    let operation = if request.interface == DEPOSIT_INTERFACE { "deposit" } else { "withdraw" };
    let intent = format!(
        r#"{{ "spec": "sdp-intents@1.0", "kind": "intent",
             "interface": "chewing.glass/vault.{operation}@^1",
             "implementation": "chewing.glass/{id}@^1",
             "inputs": {{ "owner": "{owner}", "vault": "{RESERVE}", "asset": "{asset}", {amounts} }},
             "options": {{ "verifyIntent": false }} }}"#,
        id = request.id,
        owner = wallets.owner.pubkey(),
        asset = request.asset,
        amounts = request.amounts,
    );

    Documents::compile(&[request.interface], &[request.implementation], &intent, &wallets.fee_payer.pubkey())
}

fn sol_deposit(amount: u64, min_shares: u64) -> Request<'static> {
    Request {
        interface: DEPOSIT_INTERFACE,
        implementation: SOL_DEPOSIT_IMPLEMENTATION,
        id: "kamino.lend.vault.deposit.sol",
        asset: SYSTEM_PROGRAM,
        amounts: format!(r#""amount": "{amount}", "minShares": "{min_shares}""#),
    }
}

fn sol_withdrawal(shares: u64, min_amount: u64) -> Request<'static> {
    Request {
        interface: WITHDRAW_INTERFACE,
        implementation: SOL_WITHDRAW_IMPLEMENTATION,
        id: "kamino.lend.vault.withdraw.sol",
        asset: SYSTEM_PROGRAM,
        amounts: format!(r#""shares": "{shares}", "minAmount": "{min_amount}""#),
    }
}

fn programs(plan: &Plan) -> Vec<String> {
    built(plan).iter().map(|instruction| Address::new_from_array(instruction.program.0).to_string()).collect()
}

fn refused(code: Refusal) -> Option<PlanError> {
    Some(PlanError::Refused { code: code.code().into(), message: code.message().into() })
}

fn lamports(svm: &anchor_v2_testing::litesvm::LiteSVM, address: &Address) -> u64 {
    svm.get_account(address).map_or(0, |account| account.lamports)
}

#[test]
fn deposits_sol_through_a_new_wrapped_account_that_it_closes() {
    let Setup { mut svm, wallets } = setup(Holdings { lamports: 2 * SOL, wrapped_sol: 0, collateral: 0 }).unwrap();
    let owner = wallets.owner.pubkey();
    let plan = prepare(&svm, &documents(&wallets, &sol_deposit(SOL, 1)).unwrap()).unwrap();

    let klend = KLEND.to_string();
    assert_eq!(
        programs(&plan),
        [ASSOCIATED_TOKEN, ASSOCIATED_TOKEN, SYSTEM_PROGRAM, TOKEN_PROGRAM, &klend, &klend, TOKEN_PROGRAM]
    );

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    assert_eq!(lamports(&svm, &owner), SOL);
    assert!(svm.get_account(&token_address(&owner, &WRAPPED_SOL).unwrap()).is_none_or(|account| account.lamports == 0));
    assert!(balance(&svm, &owner, &COLLATERAL_MINT).unwrap() > 0);
}

#[test]
fn deposits_sol_through_an_existing_wrapped_account_and_closes_it_to_the_owner() {
    let holdings = Holdings { lamports: 2 * SOL, wrapped_sol: 5, collateral: 0 };
    let Setup { mut svm, wallets } = setup(holdings).unwrap();
    let owner = wallets.owner.pubkey();
    let wrapped = token_address(&owner, &WRAPPED_SOL).unwrap();
    let wrapped_lamports = lamports(&svm, &wrapped);
    let plan = prepare(&svm, &documents(&wallets, &sol_deposit(SOL, 1)).unwrap()).unwrap();

    let klend = KLEND.to_string();
    assert_eq!(
        programs(&plan),
        [ASSOCIATED_TOKEN, ASSOCIATED_TOKEN, SYSTEM_PROGRAM, TOKEN_PROGRAM, &klend, &klend, TOKEN_PROGRAM]
    );

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    assert_eq!(lamports(&svm, &owner), SOL + wrapped_lamports);
    assert_eq!(lamports(&svm, &wrapped), 0);
}

#[test]
fn withdraws_sol_through_a_new_wrapped_account_that_it_closes() {
    let holdings = Holdings { lamports: OWNER_FLOAT, wrapped_sol: 0, collateral: SOL };
    let Setup { mut svm, wallets } = setup(holdings).unwrap();
    let owner = wallets.owner.pubkey();
    let plan = prepare(&svm, &documents(&wallets, &sol_withdrawal(SOL, SOL)).unwrap()).unwrap();

    let klend = KLEND.to_string();
    assert_eq!(programs(&plan), [ASSOCIATED_TOKEN, &klend, &klend, TOKEN_PROGRAM]);

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    assert!(lamports(&svm, &owner) > OWNER_FLOAT + SOL);
    assert_eq!(balance(&svm, &owner, &COLLATERAL_MINT).unwrap(), 0);
    assert!(svm.get_account(&token_address(&owner, &WRAPPED_SOL).unwrap()).is_none_or(|account| account.lamports == 0));
}

#[test]
fn deposits_and_withdraws_wrapped_sol_as_before() {
    let holdings = Holdings { lamports: OWNER_FLOAT, wrapped_sol: 2 * SOL, collateral: 0 };
    let Setup { mut svm, wallets } = setup(holdings).unwrap();
    let owner = wallets.owner.pubkey();
    let wrapped_sol = WRAPPED_SOL.to_string();
    let deposit = Request {
        interface: DEPOSIT_INTERFACE,
        implementation: DEPOSIT_IMPLEMENTATION,
        id: "kamino.lend.vault.deposit",
        asset: &wrapped_sol,
        amounts: format!(r#""amount": "{SOL}", "minShares": "1""#),
    };
    let plan = prepare(&svm, &documents(&wallets, &deposit).unwrap()).unwrap();

    let klend = KLEND.to_string();
    assert_eq!(programs(&plan), [ASSOCIATED_TOKEN, &klend, &klend]);
    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();
    assert_eq!(balance(&svm, &owner, &WRAPPED_SOL).unwrap(), SOL);

    let collateral = balance(&svm, &owner, &COLLATERAL_MINT).unwrap();
    let withdrawal = Request {
        interface: WITHDRAW_INTERFACE,
        implementation: WITHDRAW_IMPLEMENTATION,
        id: "kamino.lend.vault.withdraw",
        asset: &wrapped_sol,
        amounts: format!(r#""shares": "{collateral}", "minAmount": "1""#),
    };
    let plan = prepare(&svm, &documents(&wallets, &withdrawal).unwrap()).unwrap();

    assert_eq!(programs(&plan), [ASSOCIATED_TOKEN, &klend, &klend]);
    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();
    assert!(balance(&svm, &owner, &WRAPPED_SOL).unwrap() >= 2 * SOL - 1);
}

#[test]
fn a_sol_deposit_minimum_above_the_estimate_is_refused() {
    let Setup { svm, wallets } = setup(Holdings { lamports: 2 * SOL, wrapped_sol: 0, collateral: 0 }).unwrap();

    let result = prepare(&svm, &documents(&wallets, &sol_deposit(SOL, SOL)).unwrap());

    assert_eq!(result.err(), refused(Refusal::SharesBelowMinimum));
}

#[test]
fn a_sol_withdrawal_minimum_above_the_estimate_is_refused() {
    let Setup { svm, wallets } = setup(Holdings { lamports: OWNER_FLOAT, wrapped_sol: 0, collateral: SOL }).unwrap();

    let result = prepare(&svm, &documents(&wallets, &sol_withdrawal(SOL, 2 * SOL)).unwrap());

    assert_eq!(result.err(), refused(Refusal::AmountBelowMinimum));
}

#[test]
fn a_sol_deposit_of_more_than_the_owner_holds_is_refused() {
    let Setup { svm, wallets } = setup(Holdings { lamports: SOL, wrapped_sol: 0, collateral: 0 }).unwrap();

    let too_much = prepare(&svm, &documents(&wallets, &sol_deposit(2 * SOL, 1)).unwrap());
    let no_rent = prepare(&svm, &documents(&wallets, &sol_deposit(SOL, 1)).unwrap());

    assert_eq!(too_much.err(), refused(Refusal::InsufficientBalance));
    assert_eq!(no_rent.err(), refused(Refusal::NoSolForWrappedRent));
}

#[test]
fn a_sol_withdrawal_into_a_wrapped_account_with_a_delegate_is_refused() {
    let holdings = Holdings { lamports: OWNER_FLOAT, wrapped_sol: 5, collateral: SOL };
    let Setup { mut svm, wallets } = setup(holdings).unwrap();
    let wrapped = token_address(&wallets.owner.pubkey(), &WRAPPED_SOL).unwrap();
    let mut account = svm.get_account(&wrapped).unwrap();
    account.data.get_mut(72..108).unwrap().copy_from_slice(&[&[1, 0, 0, 0][..], &[9; 32]].concat());
    svm.set_account(wrapped, account).unwrap();

    let result = prepare(&svm, &documents(&wallets, &sol_withdrawal(SOL, 1)).unwrap());

    let wrong_accounts = pinocchio::error::ProgramError::from(sdp_intents_builder::BuildError::WrongAccounts);
    let error = format!("{:?}", result.err());
    assert!(error.contains(&format!("{wrong_accounts:?}")), "{error}");
}

#[test]
fn a_sol_withdrawal_into_a_wrapped_account_that_someone_else_funded_pays_it_all_to_the_owner() {
    let holdings = Holdings { lamports: OWNER_FLOAT, wrapped_sol: 5, collateral: SOL };
    let Setup { mut svm, wallets } = setup(holdings).unwrap();
    let owner = wallets.owner.pubkey();
    let wrapped = token_address(&owner, &WRAPPED_SOL).unwrap();
    let wrapped_lamports = lamports(&svm, &wrapped);
    let plan = prepare(&svm, &documents(&wallets, &sol_withdrawal(SOL, SOL)).unwrap()).unwrap();

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    assert!(lamports(&svm, &owner) > OWNER_FLOAT + SOL + wrapped_lamports);
    assert_eq!(lamports(&svm, &wrapped), 0);
}
