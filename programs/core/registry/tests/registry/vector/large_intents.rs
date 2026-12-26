//! The compute and the size of large intents that a Vector Ed25519 wallet sends directly, without a
//! Squads vote. Each test prints the CU, the size of the v1 transaction, the accounts that the
//! transaction names, the accounts in the recipe's account table, how many of those the registry
//! derives, and the length of the text.

use std::collections::BTreeSet;

use anchor_v2_testing::{Keypair, Signer};
use intents_compiler::Catalog;
use intents_program_testing::{load_fixture_accounts, Documents};
use intents_spec::{AddressSource, Implementation};
use solana_clock::Clock;

use super::*;
use crate::chained_flows::{NATIVE, ORCA_BUILDER, SOL_USDC_POOL, USDC, USDC_UNIT, WHIRLPOOLS};
use crate::fixture::{Named, Organization};
use crate::intents::{catalog, intent_text, read, report as compile_report};
use crate::squads::kamino::{publish_lend, Move, AMOUNT, USDC_LEND};

const SOL_POOL_ACCOUNTS: &str = include_str!("../../../../../builders/orca-builder/fixtures/sol-accounts.json");
const WHIRLPOOL: Address = Address::from_str_const("whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc");

/// The accounts of a recipe's account table, and how many of them are a PDA or an associated token
/// account.
struct RecipeTable {
    accounts: usize,
    derived: usize,
}

impl RecipeTable {
    fn of(implementation: &[u8]) -> Result<Self, Failure> {
        let debug = |error: intents_spec::SpecError| failure(format!("{error:?}"));
        let accounts = Implementation::parse(implementation).and_then(|parsed| parsed.accounts()).map_err(debug)?;
        let sources = accounts.iter().map(|account| account.address()).collect::<Result<Vec<_>, _>>().map_err(debug)?;
        let derived = sources.iter().filter(|source| is_derived(source)).count();

        Ok(Self { accounts: accounts.len(), derived })
    }
}

fn is_derived(source: &AddressSource) -> bool {
    match source {
        AddressSource::Pda { .. } | AddressSource::Ata { .. } => true,
        AddressSource::Value { .. } | AddressSource::Static { .. } | AddressSource::AccountBytes { .. } => false,
    }
}

/// The wallet that sends each intent, with SOL for the rent of the accounts that the intent opens.
fn funded_setup() -> Result<Setup, Failure> {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER)?;
    let system = setup.wallet.system_address();
    setup.svm.airdrop(&system, 5 * SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;

    Ok(setup)
}

/// Publishes `interface` and `implementation` from the definitions under `organization`. Returns the
/// catalog that compiles an intent of them.
fn publish(
    svm: &mut LiteSVM,
    organization: &Organization,
    interface: &str,
    implementation: &str,
) -> Result<Catalog, Failure> {
    let mut catalog = catalog(organization);
    let interface_text = read(&format!("interfaces/{interface}"))?;
    let interface_bytes = catalog.compile_interface(&interface_text).map_err(compile_report)?.bytes.clone();
    let implementation_text = read(&format!("implementations/{implementation}"))?;
    let implementation_bytes =
        catalog.compile_implementation(&implementation_text).map_err(compile_report)?.bytes.clone();
    organization.publish_approved(
        svm,
        &Named { name: interface, document: &interface_bytes },
        &Named { name: implementation, document: &implementation_bytes },
    )?;

    Ok(catalog)
}

fn compiled(setup: &Setup, catalog: &Catalog, intent: &str) -> Result<Documents, Failure> {
    let intent = catalog.compile_intent(intent).map_err(compile_report)?;

    Ok(Documents::from_compiled(intent, &setup.payer.pubkey()))
}

/// The owner signs the text of `documents`, and the fee payer and `new_signers` send it. Prints what
/// the transaction costs.
#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn send_measured(
    setup: &mut Setup,
    name: &str,
    documents: &Documents,
    new_signers: &[&Keypair],
) -> Result<(), Failure> {
    let plan = setup.planned(&[documents], None)?;
    let statement = setup.prepare(&plan, None)?;
    same_text_under_both_checks(setup, &plan, &statement)?;
    let text_bytes = statement.text.len();
    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let instructions = statement.instructions(signature.as_ref(), None)?;
    let transaction_bytes = sizes(&setup.payer, &instructions).map_err(failure)?.transaction;
    let accounts: BTreeSet<Address> = instructions
        .iter()
        .flat_map(|instruction| instruction.accounts.iter().map(|meta| meta.pubkey).chain([instruction.program_id]))
        .chain([setup.payer.pubkey()])
        .collect();
    let table = RecipeTable::of(&documents.implementation)?;
    let signers: Vec<&Keypair> = [&setup.payer].into_iter().chain(new_signers.iter().copied()).collect();

    let sent = send(&mut setup.svm, &instructions, &signers)?;
    println!(
        "{name}: {} CU, {transaction_bytes} bytes (v1), {} accounts, {} table accounts of which {} derived, \
         {text_bytes} text bytes",
        sent.compute_units_consumed,
        accounts.len(),
        table.accounts,
        table.derived,
    );

    Ok(())
}

#[test]
fn sends_an_orca_swap() {
    let mut setup = funded_setup().unwrap();
    let system = setup.wallet.system_address();
    let clock = setup.svm.get_sysvar::<Clock>();
    let catalog = crate::orca::fund_swap(&mut setup.svm, &setup.published.organization, &system).unwrap();
    setup.svm.set_sysvar(&clock);
    let swap = intent_text("token.swap", "orca.whirlpools.swap", &crate::orca::swap_inputs(&system));
    let documents = compiled(&setup, &catalog, &swap).unwrap();

    send_measured(&mut setup, "Vector Ed25519 Orca swap", &documents, &[]).unwrap();
    let source = associated_token_account(&system, &USDC);
    assert_eq!(token_amount(&setup.svm, &source), Some(900 * USDC_UNIT));
}

#[test]
fn sends_a_kamino_lend_deposit() {
    let mut setup = funded_setup().unwrap();
    let system = setup.wallet.system_address();
    let clock = setup.svm.get_sysvar::<Clock>();
    publish_lend(&mut setup.svm, &setup.published.organization, &USDC_LEND).unwrap();
    setup.svm.set_sysvar(&clock);
    USDC_LEND.hold(&mut setup.svm, &system).unwrap();
    let catalog = USDC_LEND.catalog(&setup.published.organization, Move::Deposit).unwrap();
    let documents = compiled(&setup, &catalog, &USDC_LEND.intent(Move::Deposit, &system, AMOUNT)).unwrap();

    send_measured(&mut setup, "Vector Ed25519 Kamino Lend deposit", &documents, &[]).unwrap();
    let source = associated_token_account(&system, &USDC);
    assert_eq!(token_amount(&setup.svm, &source), Some(1_000 * USDC_UNIT - AMOUNT));
}

/// A position of 65 to 75 USDC for one SOL in the SOL/USDC pool, whose tick arrays the fixture holds.
#[test]
fn sends_a_liquidity_open() {
    let mut setup = funded_setup().unwrap();
    let system = setup.wallet.system_address();
    [ORCA_BUILDER, WHIRLPOOLS].iter().try_for_each(|program| program.add(&mut setup.svm)).unwrap();
    let clock = setup.svm.get_sysvar::<Clock>();
    load_fixture_accounts(&mut setup.svm, SOL_POOL_ACCOUNTS).unwrap();
    setup.svm.set_sysvar(&clock);
    let usdc = associated_token_account(&system, &USDC);
    set_token_account(&mut setup.svm, &usdc, &USDC, &system, 100 * USDC_UNIT).unwrap();
    let organization = &setup.published.organization;
    let catalog = publish(&mut setup.svm, organization, "liquidity.open", "orca.whirlpools.liquidity.open").unwrap();
    let position = Keypair::new();
    let inputs = format!(
        r#"{{ "owner": "{system}", "position": "{}", "pool": "{SOL_USDC_POOL}", "tokenA": "{NATIVE}",
             "tokenB": "{USDC}", "maxA": "{SOL}", "maxB": "{}", "lowerPrice": "{}", "upperPrice": "{}",
             "slippageBps": 100, "minPositionTokens": "1" }}"#,
        position.pubkey(),
        10 * USDC_UNIT,
        65 * USDC_UNIT,
        75 * USDC_UNIT,
    );
    let open = intent_text("liquidity.open", "orca.whirlpools.liquidity.open", &inputs);
    let documents = compiled(&setup, &catalog, &open).unwrap();

    send_measured(&mut setup, "Vector Ed25519 liquidity open", &documents, &[&position]).unwrap();
    let opened = Address::find_program_address(&[b"position", position.pubkey().as_ref()], &WHIRLPOOL).0;
    assert!(setup.svm.get_account(&opened).is_some());
    assert!(token_amount(&setup.svm, &usdc) < Some(100 * USDC_UNIT));
}
