//! The planner against orca-builder in LiteSVM, over the mainnet USDC/USDT pool of one slot: swaps
//! in both directions, and refusals. Each plan is sent, signed by the owner.

mod common;

use intents_planner::{Plan, PlanError};
use intents_program_testing::{built, send, SendError};
use solana_address::Address;

use anchor_v2_testing::Signer;
use common::*;
use intents_builder::refusal::common::Common;
use intents_builder::refusal::Refuses as _;
use orca_builder::Refusal;

const UNIT: u64 = 1_000_000;

const ASSOCIATED_TOKEN: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

/// The Whirlpool error `AmountOutBelowMinimum`.
const AMOUNT_OUT_BELOW_MINIMUM: u32 = 6036;

fn programs(plan: &Plan) -> Vec<String> {
    let program = |instruction: &intents_planner::Instruction| Address::new_from_array(instruction.program.0);

    built(plan).iter().map(|instruction| program(instruction).to_string()).collect()
}

fn refused(code: Refusal) -> Option<PlanError> {
    Some(PlanError::Refused { code: code.text().code.into(), message: code.text().message.into() })
}

fn usdc_for_usdt(amount: u64, min_out: u64) -> Swap {
    Swap { sell: USDC, buy: USDT, amount, min_out, pool: POOL }
}

#[test]
fn swaps_usdc_for_usdt_in_three_rounds_and_creates_the_output_account() {
    let Setup { mut svm, wallets } = setup(Holdings { usdc: 1_000 * UNIT, usdt: 0 }).unwrap();
    let documents = swap_documents(&wallets, &usdc_for_usdt(100 * UNIT, 99 * UNIT)).unwrap();

    let measured = prepare(&svm, &documents).unwrap();

    assert_eq!(measured.builder_rounds, 3);
    assert_eq!(programs(&measured.plan), [ASSOCIATED_TOKEN, &WHIRLPOOL.to_string()]);

    send(&mut svm, &measured.plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    let owner = wallets.owner.pubkey();
    assert_eq!(balance(&svm, &owner, &USDC).unwrap(), 900 * UNIT);
    assert!(balance(&svm, &owner, &USDT).unwrap() >= 99 * UNIT);
}

/// Anyone can create the owner's output account between the plan and the transaction. The build
/// creates it idempotently either way, so the plan still lands.
#[test]
fn an_output_account_that_someone_creates_after_the_plan_does_not_fail_it() {
    let Setup { mut svm, wallets } = setup(Holdings { usdc: 1_000 * UNIT, usdt: 0 }).unwrap();
    let documents = swap_documents(&wallets, &usdc_for_usdt(100 * UNIT, 99 * UNIT)).unwrap();
    let measured = prepare(&svm, &documents).unwrap();

    let owner = wallets.owner.pubkey();
    let output = token_address(&owner, &USDT).unwrap();
    svm.set_account(output, intents_program_testing::spl_token_account(&USDT, &owner, 0)).unwrap();

    send(&mut svm, &measured.plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();
    assert!(balance(&svm, &owner, &USDT).unwrap() >= 99 * UNIT);
}

#[test]
fn swaps_usdt_for_usdc_into_an_existing_account() {
    let Setup { mut svm, wallets } = setup(Holdings { usdc: 5 * UNIT, usdt: 1_000 * UNIT }).unwrap();
    let swap = Swap { sell: USDT, buy: USDC, amount: 100 * UNIT, min_out: 99 * UNIT, pool: POOL };

    let measured = prepare(&svm, &swap_documents(&wallets, &swap).unwrap()).unwrap();

    assert_eq!(programs(&measured.plan), [ASSOCIATED_TOKEN.to_string(), WHIRLPOOL.to_string()]);

    send(&mut svm, &measured.plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    let owner = wallets.owner.pubkey();
    assert_eq!(balance(&svm, &owner, &USDT).unwrap(), 900 * UNIT);
    assert!(balance(&svm, &owner, &USDC).unwrap() >= 104 * UNIT);
}

#[test]
fn the_whirlpool_program_holds_the_minimum_output() {
    let Setup { mut svm, wallets } = setup(Holdings { usdc: 1_000 * UNIT, usdt: 0 }).unwrap();
    let mut plan =
        prepare(&svm, &swap_documents(&wallets, &usdc_for_usdt(100 * UNIT, 99 * UNIT)).unwrap()).unwrap().plan;
    let swap_position = plan.intents[0].span.end - 1;
    let swap = &mut plan.transaction.instructions[swap_position];
    swap.data.splice(16..24, (101 * UNIT).to_le_bytes());

    let Err(SendError::Failed(failed)) = send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]) else {
        panic!("the swap lands");
    };

    assert!(format!("{:?}", failed.err).ends_with(&format!("Custom({AMOUNT_OUT_BELOW_MINIMUM}))")), "{:?}", failed.err);
}

#[test]
fn a_swap_of_more_than_the_owner_holds_is_refused() {
    let Setup { svm, wallets } = setup(Holdings { usdc: 10 * UNIT, usdt: 0 }).unwrap();

    let result = prepare(&svm, &swap_documents(&wallets, &usdc_for_usdt(100 * UNIT, 1)).unwrap());

    assert_eq!(result.err(), refused(Refusal::InsufficientBalance));
}

#[test]
fn a_mint_outside_the_pool_is_refused() {
    let Setup { mut svm, wallets } = setup(Holdings { usdc: 10 * UNIT, usdt: 0 }).unwrap();
    let other_mint = Address::new_unique();
    svm.set_account(other_mint, svm.get_account(&USDC).unwrap()).unwrap();
    let swap = Swap { sell: USDC, buy: other_mint, amount: UNIT, min_out: 1, pool: POOL };

    let result = prepare(&svm, &swap_documents(&wallets, &swap).unwrap());

    assert_eq!(result.err(), refused(Refusal::MintsNotInPool));
}

/// The swap passes no transfer hook accounts, so a Token-2022 mint with a hook is refused before a
/// simulation fails.
#[test]
fn a_token_2022_mint_with_a_transfer_hook_is_refused() {
    let Setup { mut svm, wallets } = setup(Holdings { usdc: 10 * UNIT, usdt: 0 }).unwrap();
    let mut usdt = svm.get_account(&USDT).unwrap();
    let hook = [&[14, 0, 64, 0][..], &[0; 32], &[9; 32]].concat();
    usdt.data = [&usdt.data[..82], &[0; 83], &[1], &hook].concat();
    usdt.owner = Address::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
    svm.set_account(USDT, usdt).unwrap();

    let result = prepare(&svm, &swap_documents(&wallets, &usdc_for_usdt(UNIT, 1)).unwrap());

    assert_eq!(result.err(), refused(Common::UnsupportedMint.into()));
}

#[test]
fn an_account_that_is_no_mint_is_refused() {
    let Setup { svm, wallets } = setup(Holdings { usdc: 10 * UNIT, usdt: 0 }).unwrap();
    let swap = Swap { sell: USDC, buy: TOKEN_PROGRAM, amount: UNIT, min_out: 1, pool: POOL };

    let result = prepare(&svm, &swap_documents(&wallets, &swap).unwrap());

    let Err(PlanError::Simulation { error, .. }) = result else {
        panic!("the swap plans");
    };

    assert!(error.contains("InvalidAccountData"), "{error}");
}

#[test]
fn a_pool_that_is_not_a_whirlpool_is_refused() {
    let Setup { svm, wallets } = setup(Holdings { usdc: 10 * UNIT, usdt: 0 }).unwrap();
    let swap = Swap { sell: USDC, buy: USDT, amount: UNIT, min_out: 1, pool: USDC };

    let result = prepare(&svm, &swap_documents(&wallets, &swap).unwrap());

    assert_eq!(result.err(), refused(Refusal::NotAWhirlpool));
}
