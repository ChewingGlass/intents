//! The planner against orca-builder in LiteSVM, over the mainnet SOL/USDC pool of one slot: swaps of
//! SOL through a wrapped SOL account in both directions, a wrapped SOL swap, and refusals. Each plan
//! is sent, signed by the owner, and a separate fee payer pays the fee and the rent.

#[allow(dead_code, reason = "each test file uses part of the shared helpers")]
mod common;

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_builder::refusal::common::Common;
use intents_planner::{Plan, PlanError};
use intents_program_testing::{
    built, fixture_program, load_fixture_accounts, send, spl_token_account, wrapped_sol_account, Documents, WRAPPED_SOL,
};
use solana_address::Address;

use common::{
    balance, prepare, token_address, Wallets, POOL as USDC_USDT_POOL, SWAP_INTERFACE, SWAP_QUOTE_IMPLEMENTATION,
    SWAP_QUOTE_INTERFACE, USDC, WHIRLPOOL,
};
use intents_builder::refusal::Refuses as _;
use orca_builder::Refusal;

const SOL_USDC_POOL: Address = Address::from_str_const("Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE");
const SYSTEM_PROGRAM: Address = Address::from_str_const("11111111111111111111111111111111");
const ASSOCIATED_TOKEN: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../../target/deploy/orca_builder.so");
const SOL_ACCOUNTS: &str = include_str!("../fixtures/sol-accounts.json");
const USDC_USDT_ACCOUNTS: &str = include_str!("../fixtures/accounts.json");
const SWAP_IMPLEMENTATION: &str =
    include_str!("../../../../fixtures/definitions/swap-1.x/implementations/orca/whirlpools/swap.json");
const FROM_SOL_IMPLEMENTATION: &str =
    include_str!("../../../../fixtures/definitions/swap-1.x/implementations/orca/whirlpools/swap/fromSol.json");
const TO_SOL_IMPLEMENTATION: &str =
    include_str!("../../../../fixtures/definitions/swap-1.x/implementations/orca/whirlpools/swap/toSol.json");

const SWAP_2: &str = include_str!("../../../../definitions/solana.org/compiled/interfaces/token/swap.json");
const FROM_SOL_2: &str =
    include_str!("../../../../definitions/chewing.glass/compiled/implementations/orca/whirlpools/swap/fromSol.json");

const SOL: u64 = 1_000_000_000;
const USDC_UNIT: u64 = 1_000_000;
/// Lamports that the owner holds for the rent of a wrapped SOL account.
const OWNER_FLOAT: u64 = SOL.div_euclid(100);

/// The Whirlpool error `AmountOutBelowMinimum`.
const AMOUNT_OUT_BELOW_MINIMUM: u32 = 6036;

/// What the owner holds before the plan. A zero token amount has no token account.
struct Holdings {
    lamports: u64,
    wrapped_sol: u64,
    usdc: u64,
}

struct Setup {
    svm: LiteSVM,
    wallets: Wallets,
}

fn setup(holdings: Holdings) -> Result<Setup, String> {
    let debug = |error: &dyn core::fmt::Debug| format!("{error:?}");
    let mut svm = intents_program_testing::svm()?;
    svm.add_program(orca_builder::id(), BUILDER_PROGRAM).map_err(|error| debug(&error))?;
    let whirlpool = fixture_program(env!("CARGO_MANIFEST_DIR"), "whirlpool.so")?;
    svm.add_program(WHIRLPOOL, &whirlpool).map_err(|error| debug(&error))?;
    load_fixture_accounts(&mut svm, USDC_USDT_ACCOUNTS)?;
    load_fixture_accounts(&mut svm, SOL_ACCOUNTS)?;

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

    if holdings.usdc > 0 {
        let account = spl_token_account(&USDC, &owner, holdings.usdc);
        svm.set_account(token_address(&owner, &USDC)?, account).map_err(|error| debug(&error))?;
    }

    Ok(Setup { svm, wallets })
}

/// A swap through the implementation `id`, whose document is `implementation`.
struct Swap<'a> {
    implementation: &'a str,
    id: &'a str,
    sell: Address,
    buy: Address,
    amount: u64,
    min_out: u64,
    pool: Address,
}

fn documents(wallets: &Wallets, swap: &Swap<'_>) -> Result<Documents, String> {
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent",
             "interface": "solana.org/token.swap@^1",
             "implementation": "chewing.glass/{}@^1",
             "inputs": {{ "owner": "{}", "sell": "{}", "buy": "{}", "amount": "{}", "minOut": "{}", "pool": "{}" }} }}"#,
        swap.id,
        wallets.owner.pubkey(),
        swap.sell,
        swap.buy,
        swap.amount,
        swap.min_out,
        swap.pool,
    );

    Documents::compile(
        &[SWAP_QUOTE_INTERFACE, SWAP_INTERFACE],
        &[SWAP_QUOTE_IMPLEMENTATION, swap.implementation],
        &intent,
        &wallets.fee_payer.pubkey(),
    )
    .map(Documents::built_only)
}

/// The swap at 2.0.0, whose pool is an input of the Orca implementation.
fn documents_2(wallets: &Wallets, swap: &Swap<'_>) -> Result<Documents, String> {
    let intent = format!(
        r#"{{ "spec": "intents@1", "kind": "intent",
             "interface": "solana.org/token.swap@^2",
             "implementation": "chewing.glass/{}@^2",
             "inputs": {{ "owner": "{}", "sell": "{}", "buy": "{}", "amount": "{}", "minOut": "{}", "pool": "{}" }} }}"#,
        swap.id,
        wallets.owner.pubkey(),
        swap.sell,
        swap.buy,
        swap.amount,
        swap.min_out,
        swap.pool,
    );

    Documents::compile(&[SWAP_2], &[swap.implementation], &intent, &wallets.fee_payer.pubkey())
        .map(Documents::built_only)
}

fn sol_for_usdc(amount: u64, min_out: u64) -> Swap<'static> {
    Swap {
        implementation: FROM_SOL_IMPLEMENTATION,
        id: "orca.whirlpools.swap.fromSol",
        sell: SYSTEM_PROGRAM,
        buy: USDC,
        amount,
        min_out,
        pool: SOL_USDC_POOL,
    }
}

fn usdc_for_sol(amount: u64, min_out: u64) -> Swap<'static> {
    Swap {
        implementation: TO_SOL_IMPLEMENTATION,
        id: "orca.whirlpools.swap.toSol",
        sell: USDC,
        buy: SYSTEM_PROGRAM,
        amount,
        min_out,
        pool: SOL_USDC_POOL,
    }
}

fn programs(plan: &Plan) -> Vec<String> {
    built(plan).iter().map(|instruction| Address::new_from_array(instruction.program.0).to_string()).collect()
}

fn refused(code: Refusal) -> Option<PlanError> {
    Some(PlanError::Refused { code: code.text().code.into(), message: code.text().message.into() })
}

fn lamports(svm: &LiteSVM, address: &Address) -> u64 {
    svm.get_account(address).map_or(0, |account| account.lamports)
}

fn temporary_wrapped_sol(owner: &Address) -> Result<Address, String> {
    let wrapped = intents_builder::wrapped_sol::WrappedSol::of(owner).map_err(|error| format!("{error:?}"))?;

    Ok(*wrapped.address())
}

fn wrapped_sol_is_closed(svm: &LiteSVM, owner: &Address) -> bool {
    temporary_wrapped_sol(owner).is_ok_and(|address| lamports(svm, &address) == 0)
}

#[test]
fn swaps_sol_for_usdc_through_a_new_wrapped_account_that_it_closes() {
    let Setup { mut svm, wallets } = setup(Holdings { lamports: 2 * SOL, wrapped_sol: 0, usdc: 0 }).unwrap();
    let owner = wallets.owner.pubkey();
    let plan = prepare(&svm, &documents(&wallets, &sol_for_usdc(SOL, USDC_UNIT)).unwrap()).unwrap().plan;

    let whirlpool = WHIRLPOOL.to_string();
    let system = SYSTEM_PROGRAM.to_string();
    assert_eq!(programs(&plan), [&system, &system, TOKEN_PROGRAM, ASSOCIATED_TOKEN, &whirlpool, TOKEN_PROGRAM]);

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    assert_eq!(lamports(&svm, &owner), SOL);
    assert!(balance(&svm, &owner, &USDC).unwrap() >= USDC_UNIT);
    assert!(wrapped_sol_is_closed(&svm, &owner));
}

#[test]
fn swaps_sol_for_usdc_at_version_2_as_at_version_1() {
    let Setup { mut svm, wallets } = setup(Holdings { lamports: 2 * SOL, wrapped_sol: 0, usdc: 0 }).unwrap();
    let owner = wallets.owner.pubkey();
    let swap = Swap { implementation: FROM_SOL_2, ..sol_for_usdc(SOL, USDC_UNIT) };
    let plan = prepare(&svm, &documents_2(&wallets, &swap).unwrap()).unwrap().plan;

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    assert_eq!(lamports(&svm, &owner), SOL);
    assert!(balance(&svm, &owner, &USDC).unwrap() >= USDC_UNIT);
    assert!(wrapped_sol_is_closed(&svm, &owner));
}

#[test]
fn swaps_usdc_for_sol_through_a_new_wrapped_account_that_it_closes() {
    let holdings = Holdings { lamports: OWNER_FLOAT, wrapped_sol: 0, usdc: 100 * USDC_UNIT };
    let Setup { mut svm, wallets } = setup(holdings).unwrap();
    let owner = wallets.owner.pubkey();
    let plan = prepare(&svm, &documents(&wallets, &usdc_for_sol(100 * USDC_UNIT, SOL.div_euclid(1_000))).unwrap())
        .unwrap()
        .plan;

    let system = SYSTEM_PROGRAM.to_string();
    assert_eq!(programs(&plan), [&system, &system, TOKEN_PROGRAM, &WHIRLPOOL.to_string(), TOKEN_PROGRAM]);

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    assert!(lamports(&svm, &owner) >= OWNER_FLOAT + SOL.div_euclid(1_000));
    assert_eq!(balance(&svm, &owner, &USDC).unwrap(), 0);
    assert!(wrapped_sol_is_closed(&svm, &owner));
}

#[test]
fn swaps_wrapped_sol_as_before() {
    let Setup { mut svm, wallets } = setup(Holdings { lamports: OWNER_FLOAT, wrapped_sol: 2 * SOL, usdc: 0 }).unwrap();
    let owner = wallets.owner.pubkey();
    let swap = Swap {
        implementation: SWAP_IMPLEMENTATION,
        id: "orca.whirlpools.swap",
        sell: WRAPPED_SOL,
        ..sol_for_usdc(SOL, USDC_UNIT)
    };
    let plan = prepare(&svm, &documents(&wallets, &swap).unwrap()).unwrap().plan;

    assert_eq!(programs(&plan), [ASSOCIATED_TOKEN, &WHIRLPOOL.to_string()]);

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    assert_eq!(balance(&svm, &owner, &WRAPPED_SOL).unwrap(), SOL);
    assert!(balance(&svm, &owner, &USDC).unwrap() >= USDC_UNIT);
}

#[test]
fn a_sol_swap_minimum_above_the_pool_price_fails_in_the_whirlpool_program() {
    let Setup { svm, wallets } = setup(Holdings { lamports: 2 * SOL, wrapped_sol: 0, usdc: 0 }).unwrap();

    let result = prepare(&svm, &documents(&wallets, &sol_for_usdc(SOL, 1_000_000 * USDC_UNIT)).unwrap());
    let error = format!("{:?}", result.err());

    assert!(error.contains(&format!("Custom({AMOUNT_OUT_BELOW_MINIMUM})")), "{error}");
}

#[test]
fn a_sol_swap_in_a_pool_without_wrapped_sol_is_refused() {
    let Setup { svm, wallets } = setup(Holdings { lamports: 2 * SOL, wrapped_sol: 0, usdc: 0 }).unwrap();
    let swap = Swap { pool: USDC_USDT_POOL, ..sol_for_usdc(SOL, 1) };

    let result = prepare(&svm, &documents(&wallets, &swap).unwrap());

    assert_eq!(result.err(), refused(Refusal::NoWrappedSolSide));
}

#[test]
fn a_sol_swap_of_more_than_the_owner_holds_is_refused() {
    let Setup { svm, wallets } = setup(Holdings { lamports: SOL, wrapped_sol: 0, usdc: 0 }).unwrap();

    let too_much = prepare(&svm, &documents(&wallets, &sol_for_usdc(2 * SOL, 1)).unwrap());
    let no_rent = prepare(&svm, &documents(&wallets, &sol_for_usdc(SOL, 1)).unwrap());

    assert_eq!(too_much.err(), refused(Refusal::InsufficientBalance));
    assert_eq!(no_rent.err(), refused(Refusal::Common(Common::NoSolForWrappedRent)));
}

#[test]
fn lamports_that_someone_sent_to_the_wrapped_sol_address_go_to_the_owner() {
    let holdings = Holdings { lamports: OWNER_FLOAT, wrapped_sol: 0, usdc: 100 * USDC_UNIT };
    let Setup { mut svm, wallets } = setup(holdings).unwrap();
    let owner = wallets.owner.pubkey();
    svm.airdrop(&temporary_wrapped_sol(&owner).unwrap(), 1_000_000).unwrap();
    let plan = prepare(&svm, &documents(&wallets, &usdc_for_sol(100 * USDC_UNIT, SOL.div_euclid(1_000))).unwrap())
        .unwrap()
        .plan;

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    assert!(lamports(&svm, &owner) >= OWNER_FLOAT + SOL.div_euclid(1_000) + 1_000_000);
    assert!(wrapped_sol_is_closed(&svm, &owner));
}

#[test]
fn a_sol_swap_leaves_the_owners_wrapped_sol_account_alone() {
    let holdings = Holdings { lamports: 2 * SOL, wrapped_sol: 5, usdc: 0 };
    let Setup { mut svm, wallets } = setup(holdings).unwrap();
    let owner = wallets.owner.pubkey();
    let plan = prepare(&svm, &documents(&wallets, &sol_for_usdc(SOL, USDC_UNIT)).unwrap()).unwrap().plan;

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner]).unwrap();

    assert_eq!(lamports(&svm, &owner), SOL);
    assert_eq!(balance(&svm, &owner, &WRAPPED_SOL).unwrap(), 5);
}
