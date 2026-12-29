//! The planner against orca-builder in LiteSVM, over the mainnet SOL/USDC pool of one slot: a
//! position's whole life, from open to close, its reads, and each refusal. Each plan is sent, signed by
//! the owner, and a separate fee payer pays the fee and the rent.

#[allow(dead_code, reason = "each test file uses part of the shared helpers")]
mod common;

use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::PlanError;
use intents_program_testing::{fixture_program, load_fixture_accounts, read, send, spl_token_account, Documents};
use solana_address::Address;

use common::{balance, prepare, token_address, Holdings, Wallets, POOL as USDC_USDT_POOL, USDC, USDT, WHIRLPOOL};
use intents_builder::refusal::Refuses as _;
use orca_builder::Refusal;

const SOL_USDC_POOL: Address = Address::from_str_const("Czfq3xZZDmsdGdUyrNLtRhGc47cXcZtLG4crryfu44zE");
const TOKEN_PROGRAM: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const SYSTEM_PROGRAM: Address = Address::from_str_const("11111111111111111111111111111111");
const TOKEN_2022: Address = Address::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const ASSOCIATED_TOKEN: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");

const BUILDER_PROGRAM: &[u8] = include_bytes!("../../../target/deploy/orca_builder.so");
const SOL_ACCOUNTS: &str = include_str!("../fixtures/sol-accounts.json");
const SWAP_INTERFACE: &str = include_str!("../../../../fixtures/definitions/swap-1.x/interfaces/token/swap.json");
const SWAP_QUOTE_INTERFACE: &str =
    include_str!("../../../../fixtures/definitions/swap-1.x/interfaces/token/swap/quote.json");
const SWAP_QUOTE_IMPLEMENTATION: &str =
    include_str!("../../../../fixtures/definitions/swap-1.x/implementations/orca/whirlpools/swap/quote.json");
const FROM_SOL_IMPLEMENTATION: &str =
    include_str!("../../../../fixtures/definitions/swap-1.x/implementations/orca/whirlpools/swap/fromSol.json");

/// The liquidity interfaces are of solana.org, and the Orca implementations of chewing.glass.
macro_rules! definition {
    ("interfaces", $path:literal) => {
        include_str!(concat!("../../../../definitions/solana.org/compiled/interfaces/", $path))
    };
    ("implementations", $path:literal) => {
        include_str!(concat!("../../../../definitions/chewing.glass/compiled/implementations/", $path))
    };
}

const OPEN: [&str; 2] = [
    definition!("interfaces", "liquidity/open.json"),
    definition!("implementations", "orca/whirlpools/liquidity/open.json"),
];
const ADD: [&str; 2] = [
    definition!("interfaces", "liquidity/add.json"),
    definition!("implementations", "orca/whirlpools/liquidity/add.json"),
];
const REMOVE: [&str; 2] = [
    definition!("interfaces", "liquidity/remove.json"),
    definition!("implementations", "orca/whirlpools/liquidity/remove.json"),
];
const COLLECT: [&str; 2] = [
    definition!("interfaces", "liquidity/collect.json"),
    definition!("implementations", "orca/whirlpools/liquidity/collect.json"),
];
const CLOSE: [&str; 2] = [
    definition!("interfaces", "liquidity/close.json"),
    definition!("implementations", "orca/whirlpools/liquidity/close.json"),
];
const POSITION: [&str; 2] = [
    definition!("interfaces", "liquidity/position.json"),
    definition!("implementations", "orca/whirlpools/liquidity/position.json"),
];
const OPEN_QUOTE: [&str; 2] = [
    definition!("interfaces", "liquidity/open/quote.json"),
    definition!("implementations", "orca/whirlpools/liquidity/open/quote.json"),
];
const REMOVE_QUOTE: [&str; 2] = [
    definition!("interfaces", "liquidity/remove/quote.json"),
    definition!("implementations", "orca/whirlpools/liquidity/remove/quote.json"),
];
const COLLECT_QUOTE: [&str; 2] = [
    definition!("interfaces", "liquidity/collect/quote.json"),
    definition!("implementations", "orca/whirlpools/liquidity/collect/quote.json"),
];

const SOL: u64 = 1_000_000_000;
const USDC_UNIT: u64 = 1_000_000;

/// The fixture's pool is at tick -26721, about 69 USDC for one SOL. The tick arrays of 65 and 75 USDC
/// are in the fixture. Those of 60 and 80 USDC are not, so an open creates them.
const NEAR: Range = Range { lower: 65 * USDC_UNIT, upper: 75 * USDC_UNIT };
const WIDE: Range = Range { lower: 60 * USDC_UNIT, upper: 80 * USDC_UNIT };

#[derive(Clone, Copy)]
struct Range {
    lower: u64,
    upper: u64,
}

struct Setup {
    svm: LiteSVM,
    wallets: Wallets,
}

fn setup(usdc: u64) -> Result<Setup, String> {
    let debug = |error: &dyn core::fmt::Debug| format!("{error:?}");
    let mut svm = intents_program_testing::svm()?;
    svm.add_program(orca_builder::id(), BUILDER_PROGRAM).map_err(|error| debug(&error))?;
    let whirlpool = fixture_program(env!("CARGO_MANIFEST_DIR"), "whirlpool.so")?;
    svm.add_program(WHIRLPOOL, &whirlpool).map_err(|error| debug(&error))?;
    load_fixture_accounts(&mut svm, SOL_ACCOUNTS)?;

    let wallets = Wallets { fee_payer: Keypair::new(), owner: Keypair::new() };
    let owner = wallets.owner.pubkey();
    svm.airdrop(&wallets.fee_payer.pubkey(), 10 * SOL).map_err(|failed| debug(&failed.err))?;
    svm.airdrop(&owner, 5 * SOL).map_err(|failed| debug(&failed.err))?;

    if usdc > 0 {
        let account = spl_token_account(&USDC, &owner, usdc);
        svm.set_account(token_address(&owner, &USDC)?, account).map_err(|error| debug(&error))?;
    }

    Ok(Setup { svm, wallets })
}

fn intent(interface: &str, implementation: &str, inputs: &str) -> String {
    let major = match interface {
        "liquidity.open" | "liquidity.add" => 3,
        _ => 1,
    };

    format!(
        r#"{{ "spec": "intents@1", "kind": "intent",
             "interface": "solana.org/{interface}@^{major}",
             "implementation": "chewing.glass/{implementation}@^{major}",
             "inputs": {{ {inputs} }} }}"#
    )
}

fn compile(documents: [&str; 2], id: &str, inputs: &str, fee_payer: &Address) -> Result<Documents, String> {
    let implementation = format!("orca.whirlpools.{id}");
    let text = intent(id, &implementation, inputs);
    let [interface, implementation] = documents;

    Documents::compile(&[interface], &[implementation], &text, fee_payer).map(Documents::built_only)
}

struct Open {
    pool: Address,
    token_a: Address,
    token_b: Address,
    max_a: u64,
    max_b: u64,
    range: Range,
}

/// USDC binds: 10 USDC in the range buys liquidity that holds well under 1 SOL.
const SOL_AND_USDC: Open = Open {
    pool: SOL_USDC_POOL,
    token_a: SYSTEM_PROGRAM,
    token_b: USDC,
    max_a: SOL,
    max_b: 10 * USDC_UNIT,
    range: NEAR,
};

/// The owner pays the rent of an open, as a PDA wallet does.
fn open_documents(wallets: &Wallets, position: &Address, open: &Open) -> Result<Documents, String> {
    Ok(open_documents_paid_by(wallets, position, open)?.with_rent_payer(&wallets.owner.pubkey()))
}

fn open_documents_paid_by(wallets: &Wallets, position: &Address, open: &Open) -> Result<Documents, String> {
    let inputs = format!(
        r#""owner": "{}", "position": "{position}", "pool": "{}", "tokenA": "{}", "tokenB": "{}",
           "maxA": "{}", "maxB": "{}", "lowerPrice": "{}", "upperPrice": "{}", "slippageBps": 100, "minPositionTokens": "1""#,
        wallets.owner.pubkey(),
        open.pool,
        open.token_a,
        open.token_b,
        open.max_a,
        open.max_b,
        open.range.lower,
        open.range.upper,
    );

    compile(OPEN, "liquidity.open", &inputs, &wallets.fee_payer.pubkey())
}

fn position_token_account(owner: &Address, position: &Address) -> Result<Address, String> {
    intents_builder::offchain::find_associated_token_address(owner, position, &TOKEN_2022)
        .ok_or("no position token account".into())
}

fn position_account(position: &Address) -> Address {
    Address::find_program_address(&[b"position", position.as_ref()], &WHIRLPOOL).0
}

fn lamports(svm: &LiteSVM, address: &Address) -> u64 {
    svm.get_account(address).map_or(0, |account| account.lamports)
}

/// The amount of a token account, or zero when it does not exist.
fn token_amount(svm: &LiteSVM, account: &Address) -> Result<u64, String> {
    svm.get_account(account).map_or(Ok(0), |account| u64_at(&account.data, 64))
}

fn refused(code: Refusal) -> PlanError {
    PlanError::Refused { code: code.text().code.into(), message: code.text().message.into() }
}

fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}

/// Opens a position of `open`, and returns its mint.
fn open_position(svm: &mut LiteSVM, wallets: &Wallets, open: &Open) -> Result<Address, String> {
    let position = Keypair::new();
    let plan = prepare(svm, &open_documents(wallets, &position.pubkey(), open)?).map_err(debug)?.plan;

    send(svm, &plan, &[&wallets.fee_payer, &wallets.owner, &position]).map_err(debug)?;

    Ok(position.pubkey())
}

/// Sends a plan of `documents`, signed by the owner.
fn land(svm: &mut LiteSVM, wallets: &Wallets, documents: &Documents) -> Result<(), String> {
    let plan = prepare(svm, documents).map_err(debug)?.plan;

    send(svm, &plan, &[&wallets.fee_payer, &wallets.owner]).map(|_| ()).map_err(debug)
}

/// The outputs of a read, in borsh.
fn read_outputs(
    svm: &LiteSVM,
    documents: [&str; 2],
    id: &str,
    inputs: &str,
    fee_payer: &Address,
) -> Result<Vec<u8>, String> {
    let documents = compile(documents, id, inputs, fee_payer)?;

    read(svm, &documents).map(|run| run.result.outputs)
}

fn u64_at(bytes: &[u8], offset: usize) -> Result<u64, String> {
    let chunk = bytes.get(offset..).and_then(|rest| rest.first_chunk::<8>()).ok_or("no u64 there")?;

    Ok(u64::from_le_bytes(*chunk))
}

fn u128_at(bytes: &[u8], offset: usize) -> Result<u128, String> {
    let chunk = bytes.get(offset..).and_then(|rest| rest.first_chunk::<16>()).ok_or("no u128 there")?;

    Ok(u128::from_le_bytes(*chunk))
}

fn address_at(bytes: &[u8], offset: usize) -> Result<Address, String> {
    let chunk = bytes.get(offset..).and_then(|rest| rest.first_chunk::<32>()).ok_or("no address there")?;

    Ok(Address::new_from_array(*chunk))
}

/// `liquidity.position`: the amounts, the prices of the range, whether the price is in it, both
/// mints, the position mint, the pool, the liquidity and the fees.
struct PositionRead {
    amount_a: u64,
    amount_b: u64,
    lower_price: u64,
    upper_price: u64,
    in_range: bool,
    token_a: Address,
    token_b: Address,
    token: Address,
    pool: Address,
    liquidity: u128,
    fees_a: u64,
    fees_b: u64,
}

fn read_position(svm: &LiteSVM, wallets: &Wallets, position: &Address) -> Result<PositionRead, String> {
    let inputs = format!(r#""position": "{position}""#);
    let outputs = read_outputs(svm, POSITION, "liquidity.position", &inputs, &wallets.fee_payer.pubkey())?;

    Ok(PositionRead {
        amount_a: u64_at(&outputs, 0)?,
        amount_b: u64_at(&outputs, 8)?,
        lower_price: u64_at(&outputs, 16)?,
        upper_price: u64_at(&outputs, 24)?,
        in_range: outputs.get(32) == Some(&1),
        token_a: address_at(&outputs, 33)?,
        token_b: address_at(&outputs, 65)?,
        token: address_at(&outputs, 97)?,
        pool: address_at(&outputs, 129)?,
        liquidity: u128_at(&outputs, 161)?,
        fees_a: u64_at(&outputs, 177)?,
        fees_b: u64_at(&outputs, 185)?,
    })
}

/// The least amounts of A and B that a quote names, and both mints.
#[derive(Debug)]
struct Quote {
    min_a: u64,
    min_b: u64,
    token_a: Address,
    token_b: Address,
}

fn quote(outputs: &[u8]) -> Result<Quote, String> {
    Ok(Quote {
        min_a: u64_at(outputs, 0)?,
        min_b: u64_at(outputs, 8)?,
        token_a: address_at(outputs, 16)?,
        token_b: address_at(outputs, 48)?,
    })
}

fn remove_quote(svm: &LiteSVM, wallets: &Wallets, position: &Address, share_bps: u16) -> Result<Quote, String> {
    let inputs = format!(r#""position": "{position}", "shareBps": {share_bps}, "slippageBps": 100"#);

    quote(&read_outputs(svm, REMOVE_QUOTE, "liquidity.remove.quote", &inputs, &wallets.fee_payer.pubkey())?)
}

fn collect_quote(svm: &LiteSVM, wallets: &Wallets, position: &Address) -> Result<Quote, String> {
    let inputs = format!(r#""position": "{position}""#);

    quote(&read_outputs(svm, COLLECT_QUOTE, "liquidity.collect.quote", &inputs, &wallets.fee_payer.pubkey())?)
}

fn held_inputs(owner: &Address, position: &Address, quote: &Quote) -> String {
    format!(
        r#""owner": "{owner}", "position": "{position}", "tokenA": "{}", "tokenB": "{}", "minA": "{}", "minB": "{}""#,
        quote.token_a, quote.token_b, quote.min_a, quote.min_b
    )
}

fn remove_documents(wallets: &Wallets, position: &Address, share_bps: u16, quote: &Quote) -> Result<Documents, String> {
    let inputs = format!(r#"{}, "shareBps": {share_bps}"#, held_inputs(&wallets.owner.pubkey(), position, quote));

    compile(REMOVE, "liquidity.remove", &inputs, &wallets.fee_payer.pubkey())
}

fn collect_documents(wallets: &Wallets, position: &Address, quote: &Quote) -> Result<Documents, String> {
    let inputs = held_inputs(&wallets.owner.pubkey(), position, quote);

    compile(COLLECT, "liquidity.collect", &inputs, &wallets.fee_payer.pubkey())
}

fn add_documents(wallets: &Wallets, owner: &Address, position: &Address, max: [u64; 2]) -> Result<Documents, String> {
    let [max_a, max_b] = max;
    let inputs = format!(
        r#""owner": "{owner}", "position": "{position}", "tokenA": "{SYSTEM_PROGRAM}", "tokenB": "{USDC}",
           "maxA": "{max_a}", "maxB": "{max_b}", "slippageBps": 100"#
    );

    compile(ADD, "liquidity.add", &inputs, &wallets.fee_payer.pubkey())
}

fn close_documents(wallets: &Wallets, position: &Address) -> Result<Documents, String> {
    let inputs = format!(r#""owner": "{}", "position": "{position}""#, wallets.owner.pubkey());

    compile(CLOSE, "liquidity.close", &inputs, &wallets.fee_payer.pubkey())
}

/// A swap of SOL for USDC through the pool, which pays the position's share of the pool fee.
fn swap_sol_for_usdc(svm: &mut LiteSVM, wallets: &Wallets, amount: u64) -> Result<(), String> {
    let text = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "solana.org/token.swap@^1",
             "implementation": "chewing.glass/orca.whirlpools.swap.fromSol@^1",
             "inputs": {{ "owner": "{}", "sell": "{SYSTEM_PROGRAM}", "buy": "{USDC}", "amount": "{amount}", "minOut": "1", "pool": "{SOL_USDC_POOL}" }} }}"#,
        wallets.owner.pubkey()
    );
    let documents = Documents::compile(
        &[SWAP_QUOTE_INTERFACE, SWAP_INTERFACE],
        &[SWAP_QUOTE_IMPLEMENTATION, FROM_SOL_IMPLEMENTATION],
        &text,
        &wallets.fee_payer.pubkey(),
    )
    .map(Documents::built_only)?;

    land(svm, wallets, &documents)
}

#[test]
fn a_position_opens_grows_earns_shrinks_and_closes() {
    let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let owner = wallets.owner.pubkey();
    let lamports_before = lamports(&svm, &owner);

    let position = open_position(&mut svm, &wallets, &SOL_AND_USDC).unwrap();

    let nft_account = position_token_account(&owner, &position).unwrap();
    assert_eq!(token_amount(&svm, &nft_account).unwrap(), 1);
    let spent_usdc = 100 * USDC_UNIT - balance(&svm, &owner, &USDC).unwrap();
    let spent_sol = lamports_before - lamports(&svm, &owner);
    assert_eq!(spent_usdc, SOL_AND_USDC.max_b, "USDC binds");
    assert!(spent_sol <= SOL_AND_USDC.max_a);

    let opened = read_position(&svm, &wallets, &position).unwrap();
    assert!(opened.in_range);
    assert_eq!((opened.token_a, opened.token_b, opened.token), (SYSTEM_PROGRAM, USDC, position));
    assert_eq!((opened.pool, opened.fees_a, opened.fees_b), (SOL_USDC_POOL, 0, 0));
    assert!(opened.liquidity > 0);
    assert!(opened.lower_price <= NEAR.lower && opened.upper_price >= NEAR.upper, "the range holds the typed range");
    assert!(opened.amount_a > 0 && opened.amount_a < spent_sol, "the owner also paid the rent");
    assert!(opened.amount_b + 2 >= spent_usdc && opened.amount_b <= spent_usdc);

    land(&mut svm, &wallets, &add_documents(&wallets, &owner, &position, [SOL.div_euclid(20), 5 * USDC_UNIT]).unwrap())
        .unwrap();
    let grown = read_position(&svm, &wallets, &position).unwrap();
    assert!(grown.amount_a > opened.amount_a && grown.amount_b > opened.amount_b);

    swap_sol_for_usdc(&mut svm, &wallets, SOL).unwrap();
    let fees = collect_quote(&svm, &wallets, &position).unwrap();
    assert!(fees.min_a > 0, "the swap paid the position a fee in SOL");
    assert_eq!(fees.min_b, 0);
    let earned = read_position(&svm, &wallets, &position).unwrap();
    assert_eq!((earned.fees_a, earned.fees_b), (fees.min_a, fees.min_b), "the read owes what the quote collects");

    let half = remove_quote(&svm, &wallets, &position, 5_000).unwrap();
    let usdc_before = balance(&svm, &owner, &USDC).unwrap();
    land(&mut svm, &wallets, &remove_documents(&wallets, &position, 5_000, &half).unwrap()).unwrap();
    assert!(balance(&svm, &owner, &USDC).unwrap() - usdc_before >= half.min_b);

    let sol_before = lamports(&svm, &owner);
    let fees = collect_quote(&svm, &wallets, &position).unwrap();
    land(&mut svm, &wallets, &collect_documents(&wallets, &position, &fees).unwrap()).unwrap();
    assert!(lamports(&svm, &owner) - sol_before >= fees.min_a);
    assert_eq!(collect_quote(&svm, &wallets, &position).unwrap().min_a, 0);

    let not_empty = prepare(&svm, &close_documents(&wallets, &position).unwrap());
    assert_eq!(not_empty.err(), Some(refused(Refusal::PositionNotEmpty)));

    let rest = remove_quote(&svm, &wallets, &position, 10_000).unwrap();
    land(&mut svm, &wallets, &remove_documents(&wallets, &position, 10_000, &rest).unwrap()).unwrap();
    let fees = collect_quote(&svm, &wallets, &position).unwrap();
    land(&mut svm, &wallets, &collect_documents(&wallets, &position, &fees).unwrap()).unwrap();

    let owner_before_close = lamports(&svm, &owner);
    land(&mut svm, &wallets, &close_documents(&wallets, &position).unwrap()).unwrap();

    for closed in [position, nft_account, position_account(&position)] {
        assert_eq!(lamports(&svm, &closed), 0, "{closed} closed");
    }
    assert!(lamports(&svm, &owner) > owner_before_close, "the rent returns to the owner");
}

#[test]
fn an_open_creates_the_tick_arrays_that_do_not_exist() {
    let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let wide = Open { range: WIDE, ..SOL_AND_USDC };
    let plan = prepare(&svm, &open_documents(&wallets, &Keypair::new().pubkey(), &wide).unwrap()).unwrap().plan;
    let creates = intents_program_testing::built(&plan)
        .iter()
        .filter(|instruction| instruction.data.starts_with(&[41, 33, 165, 200, 120, 231, 142, 50]))
        .count();
    assert_eq!(creates, 2);

    let position = open_position(&mut svm, &wallets, &wide).unwrap();

    assert_eq!(token_amount(&svm, &position_token_account(&wallets.owner.pubkey(), &position).unwrap()).unwrap(), 1);
}

#[test]
fn a_range_below_the_price_holds_only_usdc() {
    let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let below = Open { range: Range { lower: 50 * USDC_UNIT, upper: 60 * USDC_UNIT }, ..SOL_AND_USDC };

    let position = open_position(&mut svm, &wallets, &below).unwrap();

    let read = read_position(&svm, &wallets, &position).unwrap();
    assert!(!read.in_range);
    assert_eq!(read.amount_a, 0);
    assert!(read.amount_b + 2 >= 10 * USDC_UNIT);
}

/// Whirlpool funds a new position above its rent-exempt minimum. The planner counts every lamport
/// of the new position as rent, so a rent payer other than the owner funds it.
#[test]
fn an_open_that_another_key_funds_lands() {
    let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let position = Keypair::new();
    let documents = open_documents_paid_by(&wallets, &position.pubkey(), &SOL_AND_USDC).unwrap();
    let plan = prepare(&svm, &documents).unwrap().plan;

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner, &position]).unwrap();

    let nft_account = position_token_account(&wallets.owner.pubkey(), &position.pubkey()).unwrap();
    assert_eq!(token_amount(&svm, &nft_account).unwrap(), 1);
}

/// A pool without SOL: the rent payer funds the position, and the owner pays only USDC and USDT.
#[test]
fn an_open_of_two_tokens_that_another_key_funds_lands() {
    let holdings = Holdings { usdc: 100 * USDC_UNIT, usdt: 100 * USDC_UNIT };
    let common::Setup { mut svm, wallets } = common::setup(holdings).unwrap();
    let owner = wallets.owner.pubkey();
    let position = Keypair::new();
    let range = Range { lower: 990_000, upper: 1_010_000 };
    let open = Open {
        pool: USDC_USDT_POOL,
        token_a: USDC,
        token_b: USDT,
        max_a: 10 * USDC_UNIT,
        max_b: 10 * USDC_UNIT,
        range,
    };
    let plan = prepare(&svm, &open_documents_paid_by(&wallets, &position.pubkey(), &open).unwrap()).unwrap().plan;

    send(&mut svm, &plan, &[&wallets.fee_payer, &wallets.owner, &position]).unwrap();

    let nft_account = position_token_account(&owner, &position.pubkey()).unwrap();
    assert_eq!(token_amount(&svm, &nft_account).unwrap(), 1);
    assert_eq!(lamports(&svm, &owner), 0, "the owner holds no SOL and pays none");
}

/// The fixture's ORCA reward of the SOL/USDC pool, set to emit, with a vault that can pay it.
fn emit_orca_reward(svm: &mut LiteSVM) -> Result<Address, String> {
    const ORCA: Address = Address::from_str_const("orcaEKTdK7LKz57vaAYr9QeNsVEPfiu6QeMU1kektZE");
    const ORCA_VAULT: Address = Address::from_str_const("21yVeQh9dMDFxcgAxo7pSKBiBUeb2UmHgrf9fobEX4x9");
    const EMISSIONS_X64: core::ops::Range<usize> = 365..381;
    const SUPPLY: u64 = 1 << 62;

    let mut pool = svm.get_account(&SOL_USDC_POOL).ok_or("no pool")?;
    let emissions = pool.data.get_mut(EMISSIONS_X64).ok_or("no reward")?;
    emissions.copy_from_slice(&[[0; 8], 1_000_000_000_000u64.to_le_bytes()].concat());
    svm.set_account(SOL_USDC_POOL, pool).map_err(debug)?;

    let mint_data = [&[0; 36][..], &SUPPLY.to_le_bytes(), &[6, 1], &[0; 36]].concat();
    let mint = solana_account::Account {
        lamports: SOL,
        data: mint_data,
        owner: TOKEN_PROGRAM,
        executable: false,
        rent_epoch: 0,
    };
    svm.set_account(ORCA, mint).map_err(debug)?;
    svm.set_account(ORCA_VAULT, spl_token_account(&ORCA, &SOL_USDC_POOL, SUPPLY)).map_err(debug)?;

    Ok(ORCA)
}

fn advance_clock(svm: &mut LiteSVM, seconds: i64) {
    let mut clock = svm.get_sysvar::<solana_clock::Clock>();
    clock.unix_timestamp = clock.unix_timestamp.saturating_add(seconds);
    svm.set_sysvar(&clock);
}

/// A pool whose reward emits pays it to a position. The collect after the last decrease takes it, so
/// the position can retire.
#[test]
fn a_retire_collects_the_rewards_of_an_emitting_pool() {
    let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let owner = wallets.owner.pubkey();
    let orca = emit_orca_reward(&mut svm).unwrap();
    let position = open_position(&mut svm, &wallets, &SOL_AND_USDC).unwrap();

    advance_clock(&mut svm, 3_600);
    let rest = remove_quote(&svm, &wallets, &position, 10_000).unwrap();
    land(&mut svm, &wallets, &remove_documents(&wallets, &position, 10_000, &rest).unwrap()).unwrap();

    let state = svm.get_account(&position_account(&position)).unwrap();
    assert!(u64_at(&state.data, 160).unwrap() > 0, "the decrease updated the reward that the position owes");

    let fees = collect_quote(&svm, &wallets, &position).unwrap();
    land(&mut svm, &wallets, &collect_documents(&wallets, &position, &fees).unwrap()).unwrap();
    assert!(balance(&svm, &owner, &orca).unwrap() > 0, "the collect paid the reward");

    land(&mut svm, &wallets, &close_documents(&wallets, &position).unwrap()).unwrap();
    assert_eq!(lamports(&svm, &position_account(&position)), 0, "the position closed");
}

#[test]
fn mints_in_the_wrong_order_are_refused() {
    let Setup { svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let reversed = Open { token_a: USDC, token_b: SYSTEM_PROGRAM, ..SOL_AND_USDC };

    let result = prepare(&svm, &open_documents(&wallets, &Keypair::new().pubkey(), &reversed).unwrap());

    assert_eq!(result.err(), Some(refused(Refusal::MintsNotInPool)));
}

#[test]
fn the_open_quote_refuses_mints_that_are_not_the_pool_s() {
    let Setup { svm, wallets } = setup(0).unwrap();
    let inputs = |a: &Address, b: &Address| format!(r#""pool": "{SOL_USDC_POOL}", "tokenA": "{a}", "tokenB": "{b}""#);
    let fee_payer = wallets.fee_payer.pubkey();

    let quoted = read_outputs(&svm, OPEN_QUOTE, "liquidity.open.quote", &inputs(&SYSTEM_PROGRAM, &USDC), &fee_payer);
    let reversed = read_outputs(&svm, OPEN_QUOTE, "liquidity.open.quote", &inputs(&USDC, &SYSTEM_PROGRAM), &fee_payer);

    assert_eq!(quoted.unwrap(), 1_u64.to_le_bytes());
    assert!(reversed.unwrap_err().contains("ensure"));
}

#[test]
fn an_inverted_range_is_refused() {
    let Setup { svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let inverted = Open { range: Range { lower: NEAR.upper, upper: NEAR.lower }, ..SOL_AND_USDC };

    let result = prepare(&svm, &open_documents(&wallets, &Keypair::new().pubkey(), &inverted).unwrap());

    assert_eq!(result.err(), Some(refused(Refusal::InvertedRange)));
}

#[test]
fn a_price_that_no_tick_reaches_is_refused() {
    let Setup { svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let zero = Open { range: Range { lower: 0, upper: NEAR.upper }, ..SOL_AND_USDC };

    let result = prepare(&svm, &open_documents(&wallets, &Keypair::new().pubkey(), &zero).unwrap());

    assert_eq!(result.err(), Some(refused(Refusal::PriceOutsideTicks)));
}

#[test]
fn a_position_mint_that_exists_is_refused() {
    let Setup { svm, wallets } = setup(100 * USDC_UNIT).unwrap();

    let result = prepare(&svm, &open_documents(&wallets, &USDC, &SOL_AND_USDC).unwrap());

    assert_eq!(result.err(), Some(refused(Refusal::PositionExists)));
}

#[test]
fn more_than_the_owner_holds_is_refused() {
    let Setup { svm, wallets } = setup(USDC_UNIT).unwrap();

    let result = prepare(&svm, &open_documents(&wallets, &Keypair::new().pubkey(), &SOL_AND_USDC).unwrap());

    assert_eq!(result.err(), Some(refused(Refusal::InsufficientBalance)));
}

#[test]
fn amounts_that_buy_no_liquidity_are_refused() {
    let Setup { svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let usdc_only = Open { max_a: 0, ..SOL_AND_USDC };

    let result = prepare(&svm, &open_documents(&wallets, &Keypair::new().pubkey(), &usdc_only).unwrap());

    assert_eq!(result.err(), Some(refused(Refusal::AmountsTooSmall)));
}

#[test]
fn another_owner_cannot_change_the_position() {
    let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let position = open_position(&mut svm, &wallets, &SOL_AND_USDC).unwrap();
    let stranger = Keypair::new();
    svm.airdrop(&stranger.pubkey(), SOL).unwrap();
    svm.set_account(
        token_address(&stranger.pubkey(), &USDC).unwrap(),
        spl_token_account(&USDC, &stranger.pubkey(), USDC_UNIT),
    )
    .unwrap();

    let result = prepare(
        &svm,
        &add_documents(&wallets, &stranger.pubkey(), &position, [SOL.div_euclid(100), USDC_UNIT]).unwrap(),
    );

    assert_eq!(result.err(), Some(refused(Refusal::NotPositionOwner)));
}

#[test]
fn a_mint_that_is_no_position_is_refused() {
    let Setup { svm, wallets } = setup(100 * USDC_UNIT).unwrap();

    let result = remove_quote(&svm, &wallets, &USDC, 5_000);

    assert!(result.unwrap_err().contains(Refusal::NotAPosition.text().code));
}

#[test]
fn a_share_outside_one_to_the_whole_is_refused() {
    let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let position = open_position(&mut svm, &wallets, &SOL_AND_USDC).unwrap();
    let quote = remove_quote(&svm, &wallets, &position, 5_000).unwrap();

    let zero = prepare(&svm, &remove_documents(&wallets, &position, 0, &quote).unwrap());
    let above = remove_quote(&svm, &wallets, &position, 10_001);

    assert_eq!(zero.err(), Some(refused(Refusal::ShareOutOfRange)));
    assert!(above.unwrap_err().contains(Refusal::ShareOutOfRange.text().code));
}

/// A minimum above what the share pays fails in the Whirlpool program, after the plan.
#[test]
fn the_whirlpool_program_holds_the_minimums() {
    let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let position = open_position(&mut svm, &wallets, &SOL_AND_USDC).unwrap();
    let quote = remove_quote(&svm, &wallets, &position, 5_000).unwrap();
    let greedy = Quote { min_b: quote.min_b * 2, ..quote };

    let result = prepare(&svm, &remove_documents(&wallets, &position, 5_000, &greedy).unwrap());

    let Err(error) = result else { panic!("the plan holds a minimum above the payment") };
    assert!(format!("{error:?}").contains("6018"), "TokenMinSubceeded: {error:?}");
}

/// Sets the price of the SOL/USDC pool to `usdc_units` for one SOL, which is in the tick `tick`.
fn set_price(svm: &mut LiteSVM, usdc_units: u64, tick: i32) -> Result<(), String> {
    const SQRT_PRICE: core::ops::Range<usize> = 65..81;
    const TICK_CURRENT: core::ops::Range<usize> = 81..85;

    let sqrt_price =
        u128::MAX.div_euclid(u128::from(SOL)).saturating_mul(u128::from(usdc_units)).isqrt().saturating_add(1);

    let mut pool = svm.get_account(&SOL_USDC_POOL).ok_or("no pool")?;
    pool.data.get_mut(SQRT_PRICE).ok_or("a short pool")?.copy_from_slice(&sqrt_price.to_le_bytes());
    pool.data.get_mut(TICK_CURRENT).ok_or("a short pool")?.copy_from_slice(&tick.to_le_bytes());

    svm.set_account(SOL_USDC_POOL, pool).map_err(debug)
}

/// The planner states the price that sets the deposit's bounds, and nothing compares it with the
/// price when the transaction runs. So the text prints it, in the unit of the range's prices.
#[test]
fn the_open_text_prints_a_plan_price_at_a_bound_as_the_range_prints_it() {
    for (units, tick, printed) in [(NEAR.lower, -27_336, "65"), (NEAR.upper, -25_904, "75")] {
        let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
        set_price(&mut svm, units, tick).unwrap();

        let documents = open_documents(&wallets, &Keypair::new().pubkey(), &SOL_AND_USDC).unwrap();
        let plan = prepare(&svm, &documents).unwrap().plan;

        let expected = format!("within 100 bps of plan price {printed} of {USDC} per SOL; receive at least ");
        assert!(plan.message.contains(&expected), "{}", plan.message);
    }
}

#[test]
fn the_add_text_prints_the_plan_price() {
    let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let position = open_position(&mut svm, &wallets, &SOL_AND_USDC).unwrap();
    set_price(&mut svm, 70 * USDC_UNIT + 5, -26_594).unwrap();

    let documents = add_documents(&wallets, &wallets.owner.pubkey(), &position, [SOL.div_euclid(100), USDC_UNIT]);
    let plan = prepare(&svm, &documents.unwrap()).unwrap().plan;

    let expected = format!("within 100 bps of plan price 70.000005 of {USDC} per SOL");
    assert!(plan.message.contains(&expected), "{}", plan.message);
}

/// The text cannot print a price below one base unit of USDC for one SOL, because it rounds to zero.
#[test]
fn a_plan_price_that_rounds_to_zero_is_refused() {
    let Setup { mut svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    set_price(&mut svm, 0, i32::MIN).unwrap();

    let result = prepare(&svm, &open_documents(&wallets, &Keypair::new().pubkey(), &SOL_AND_USDC).unwrap());

    assert_eq!(result.err(), Some(refused(Refusal::UnprintablePrice)));
}

#[test]
fn the_plans_name_only_the_declared_programs() {
    let Setup { svm, wallets } = setup(100 * USDC_UNIT).unwrap();
    let plan = prepare(&svm, &open_documents(&wallets, &Keypair::new().pubkey(), &SOL_AND_USDC).unwrap()).unwrap().plan;
    let programs: Vec<Address> = intents_program_testing::built(&plan)
        .iter()
        .map(|instruction| Address::new_from_array(instruction.program.0))
        .collect();

    assert!(programs.iter().all(|program| [WHIRLPOOL, SYSTEM_PROGRAM, common::TOKEN_PROGRAM].contains(program)));
    assert!(!programs.contains(&ASSOCIATED_TOKEN));
}
