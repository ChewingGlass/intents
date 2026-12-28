//! The Orca builder's swap through `execute`, over the mainnet USDC/USDT pool fixture of
//! `orca-builder`. The build states the tick array that holds the price when the plan is made, so
//! the plan lands after the price moves one array, and the builder refuses it after two.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_builder::BuildError;
use intents_compiler::Catalog;
use intents_program_testing::{fixture_program, load_fixture_accounts, prepare, Documents};

use crate::fixture::{Named, Organization};
use crate::intents::{catalog, intent_text, read, report};
use crate::svm::{failure, funded, send_plan, svm, Failure, SOL};
use crate::token::{associated_token_account, set_token_account, token_amount};

const ORCA_BUILDER: &[u8] = include_bytes!("../../../../target/deploy/orca_builder.so");
const ORCA_BUILDER_PROGRAM: Address = Address::from_str_const("WhrfN9jPK87HKgvgGpNVwykWTXcwXDAnYtgZZCbSv3U");
const ORCA_FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../builders/orca-builder");
const POOL_ACCOUNTS: &str = include_str!("../../../../builders/orca-builder/fixtures/accounts.json");
/// The 1.x swap documents, which stay published beside the 2.0.0 ones in `definitions`.
const SWAP_1X: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../fixtures/definitions/swap-1.x");
const WHIRLPOOL: Address = Address::from_str_const("whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc");
const POOL: Address = Address::from_str_const("4fuUiYxTQ6QCrdSq9ouBYcTM7bqSwYTSyLueGZLTy4T4");
const USDC: Address = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
const USDT: Address = Address::from_str_const("Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB");
const UNIT: u64 = 1_000_000;

/// The pool's price and its current tick in the `Whirlpool` account. The fixture's tick is 12, in
/// the array of ticks 0 to 87, with a tick spacing of 1.
const SQRT_PRICE: core::ops::Range<usize> = 65..81;
const TICK_CURRENT_INDEX: core::ops::Range<usize> = 81..85;
/// A price in the next array up and one two arrays up: the Q64.64 square root of 1.0001 to the
/// power of 130.5 and of 200.5.
const ONE_ARRAY_UP: Price = Price { tick: 130, sqrt_price: 18_567_496_567_874_280_737 };
const TWO_ARRAYS_UP: Price = Price { tick: 200, sqrt_price: 18_632_593_404_087_964_326 };

/// A 1.x swap document, with the name of the one test organization as `read` gives it.
fn swap_1x(path: &str) -> Result<String, Failure> {
    let text = std::fs::read_to_string(format!("{SWAP_1X}/{path}.json")).map_err(|error| failure(error.to_string()))?;

    Ok(text.replace("\"chewing.glass/", "\"solana.org/"))
}

struct Price {
    tick: i32,
    sqrt_price: u128,
}

/// The documents of one version of the swap. The 1.x documents stay published beside 2.0.0.
#[derive(Clone, Copy)]
enum Version {
    One,
    Two,
}

/// The compiled `token.swap` and `orca.whirlpools.swap` of one version.
struct SwapDocuments {
    catalog: Catalog,
    interface: Vec<u8>,
    implementation: Vec<u8>,
    intent_interface: &'static str,
    intent_implementation: &'static str,
}

/// At 1.x the catalog also takes the 1.x quote documents, which `token.swap` 1.x binds.
fn swap_documents_of(organization: &Organization, version: Version) -> Result<SwapDocuments, Failure> {
    let mut catalog = catalog(organization);
    let [interface, implementation] = match version {
        Version::One => {
            catalog.compile_interface(&swap_1x("interfaces/token/swap/quote")?).map_err(report)?;
            catalog.compile_implementation(&swap_1x("implementations/orca/whirlpools/swap/quote")?).map_err(report)?;
            [swap_1x("interfaces/token/swap")?, swap_1x("implementations/orca/whirlpools/swap")?]
        }
        Version::Two => [read("interfaces/token/swap")?, read("implementations/orca/whirlpools/swap")?],
    };
    let interface = catalog.compile_interface(&interface).map_err(report)?.bytes.clone();
    let implementation = catalog.compile_implementation(&implementation).map_err(report)?.bytes.clone();
    let (intent_interface, intent_implementation) = match version {
        Version::One => ("token.swap@^1", "orca.whirlpools.swap@^1"),
        Version::Two => ("token.swap", "orca.whirlpools.swap"),
    };

    Ok(SwapDocuments { catalog, interface, implementation, intent_interface, intent_implementation })
}

struct Setup {
    version: Version,
    svm: LiteSVM,
    organization: Organization,
    fee_payer: Keypair,
    owner: Keypair,
}

/// Loads the pool, Whirlpools and its builder, and publishes the swap.
fn load_swap(svm: &mut LiteSVM, organization: &Organization, documents: &SwapDocuments) -> Result<(), Failure> {
    let debug = |error: &dyn core::fmt::Debug| failure(format!("{error:?}"));
    svm.add_program(ORCA_BUILDER_PROGRAM, ORCA_BUILDER).map_err(|error| debug(&error))?;
    svm.add_program(WHIRLPOOL, &fixture_program(ORCA_FIXTURES, "whirlpool.so").map_err(failure)?)
        .map_err(|error| debug(&error))?;
    load_fixture_accounts(svm, POOL_ACCOUNTS).map_err(failure)?;

    let interface = Named { name: "token.swap", document: &documents.interface };
    let implementation = Named { name: "orca.whirlpools.swap", document: &documents.implementation };

    organization.publish_approved(svm, &interface, &implementation).map(drop)
}

/// Publishes the swap and gives `owner` 1,000 USDC to swap. Returns the catalog of the swap.
pub(crate) fn fund_swap(svm: &mut LiteSVM, organization: &Organization, owner: &Address) -> Result<Catalog, Failure> {
    let documents = swap_documents_of(organization, Version::Two)?;
    load_swap(svm, organization, &documents)?;
    set_token_account(svm, &associated_token_account(owner, &USDC), &USDC, owner, 1_000 * UNIT)?;

    Ok(documents.catalog)
}

/// A swap of 100 USDC for at least 1 USDT.
pub(crate) fn swap_inputs(owner: &Address) -> String {
    format!(
        r#"{{ "owner": "{owner}", "sell": "{USDC}", "buy": "{USDT}", "amount": "{}", "minOut": "1", "pool": "{POOL}" }}"#,
        100 * UNIT,
    )
}

fn setup(version: Version) -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let organization = Organization::create(&mut svm, "solana.org")?;
    load_swap(&mut svm, &organization, &swap_documents_of(&organization, version)?)?;

    let fee_payer = funded(&mut svm, SOL)?;
    let owner = funded(&mut svm, SOL)?;
    let source = associated_token_account(&owner.pubkey(), &USDC);
    set_token_account(&mut svm, &source, &USDC, &owner.pubkey(), 1_000 * UNIT)?;

    Ok(Setup { version, svm, organization, fee_payer, owner })
}

/// The swap of [`swap_inputs`], checked by `execute`.
fn swap_documents(setup: &Setup) -> Result<Documents, Failure> {
    let inputs = swap_inputs(&setup.owner.pubkey());
    let SwapDocuments { catalog, intent_interface, intent_implementation, .. } =
        swap_documents_of(&setup.organization, setup.version)?;
    let intent =
        catalog.compile_intent(&intent_text(intent_interface, intent_implementation, &inputs)).map_err(report)?;

    Ok(Documents::from_compiled(intent, &setup.fee_payer.pubkey()))
}

fn move_price(svm: &mut LiteSVM, price: &Price) -> Result<(), Failure> {
    let mut pool = svm.get_account(&POOL).ok_or_else(|| failure("no pool".into()))?;
    let fields = [
        (SQRT_PRICE, price.sqrt_price.to_le_bytes().to_vec()),
        (TICK_CURRENT_INDEX, price.tick.to_le_bytes().to_vec()),
    ];

    for (range, bytes) in fields {
        pool.data.get_mut(range).ok_or_else(|| failure("short pool".into()))?.copy_from_slice(&bytes);
    }

    svm.set_account(POOL, pool).map_err(|error| failure(format!("{error:?}")))
}

#[test]
fn a_swap_lands_after_the_price_moves_one_tick_array() {
    for version in [Version::One, Version::Two] {
        let mut setup = setup(version).unwrap();
        let plan = prepare(&setup.svm, &swap_documents(&setup).unwrap()).unwrap();

        move_price(&mut setup.svm, &ONE_ARRAY_UP).unwrap();
        send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).unwrap();

        let output = associated_token_account(&setup.owner.pubkey(), &USDT);
        assert!(token_amount(&setup.svm, &output).unwrap() > 0);
    }
}

#[test]
fn the_builder_refuses_a_swap_after_the_price_moves_two_tick_arrays() {
    let mut setup = setup(Version::One).unwrap();
    let plan = prepare(&setup.svm, &swap_documents(&setup).unwrap()).unwrap();

    move_price(&mut setup.svm, &TWO_ARRAYS_UP).unwrap();
    let refused = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.owner]).unwrap_err();

    let pinocchio::error::ProgramError::Custom(code) = BuildError::Refused.into() else { panic!("a custom error") };
    let builder_refused = format!("{ORCA_BUILDER_PROGRAM} failed: custom program error: {code:#x}");
    assert!(refused.logs.iter().any(|log| log.ends_with(&builder_refused)), "{refused:?}");
}
