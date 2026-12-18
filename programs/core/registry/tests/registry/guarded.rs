//! Plans with the default onchain checks: `execute` snapshots each step's guards before its calls and
//! evaluates them after.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::{Plan, VerifyError};
use intents_program_testing::{definitions, prepare, prepare_intents, verify};
use intents_spec::invocation::execute_args::{ExecuteArgsView, StepView};
use registry::RegistryError;

use crate::intents::{publish_transfer, with_steps, Published};
use crate::svm::{failure, funded, send_plan, svm, units_consumed, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount};

const TEST_BUILDER_TRANSFER: &str =
    include_str!("../../../../testing/test-builder/fixtures/test-builder-transfer.json");

struct Setup {
    svm: LiteSVM,
    published: Published,
    fee_payer: Keypair,
    from: Keypair,
    to: Keypair,
}

fn setup(implementation: &'static str) -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, implementation, true)?;
    let fee_payer = funded(&mut svm, SOL)?;
    let from = funded(&mut svm, 10 * SOL)?;

    Ok(Setup { svm, published, fee_payer, from, to: Keypair::new() })
}

/// A transfer with no options, so both onchain checks are on.
fn intent(setup: &Setup, implementation: &str, mint: &Address, amount: u64) -> String {
    let memo = if mint == &Address::default() { "" } else { r#", "memo": null"# };

    format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "chewing.glass/token.transfer@^1",
  "implementation": "chewing.glass/{implementation}@^1",
  "inputs": {{ "from": "{}", "to": "{}", "mint": "{mint}", "amount": "{amount}"{memo} }}
}}"#,
        setup.from.pubkey(),
        setup.to.pubkey(),
    )
}

fn plan(
    setup: &Setup,
    implementation: &str,
    mint: &Address,
    amount: u64,
    fee_payer: &Address,
) -> Result<Plan, Failure> {
    let documents = setup.published.compile(&intent(setup, implementation, mint, amount), fee_payer)?;

    prepare(&setup.svm, &documents).map_err(|error| failure(format!("{error:?}")))
}

fn lamports(svm: &LiteSVM, address: &Address) -> Option<u64> {
    svm.get_account(address).map(|account| account.lamports)
}

/// The sender's and the recipient's lamports are the guarded values, and one `execute` runs the
/// step. The sender's transfer funds the new recipient, so the message states no rent.
#[test]
fn verifies_a_sol_transfer_with_the_default_checks() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER).unwrap();
    let plan = plan(&setup, "system.token.transfer", &Address::default(), 2 * SOL, &setup.fee_payer.pubkey()).unwrap();

    assert_eq!(plan.transaction.instructions.len(), 1);
    assert!(!plan.message.contains("Checked:"), "a fully checked intent states no checks: {}", plan.message);

    let sent = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();
    let units = units_consumed(&sent.logs, &registry::ID).unwrap();
    println!("execute with assertions, system.token.transfer: {units} CU, the plan {} CU", plan.units_consumed);

    assert_eq!(lamports(&setup.svm, &setup.to.pubkey()), Some(2 * SOL));
}

/// The sender pays the fee and the rent, so its lamports may fall by the rent cap, and its token
/// account by the amount.
#[test]
fn verifies_a_token_transfer_that_its_sender_pays_for() {
    let mut setup = setup(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let mint = Keypair::new().pubkey();
    let source = associated_token_account(&setup.from.pubkey(), &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &setup.from.pubkey(), 500_000_000).unwrap();

    let plan = plan(&setup, "splToken.transfer", &mint, 100_000_000, &setup.from.pubkey()).unwrap();

    let rent = setup.svm.minimum_balance_for_rent_exemption(165);
    assert_eq!(plan.transaction.instructions.len(), 1);
    let rent_sol = format!("0.{rent:09}");
    let rent_sol = rent_sol.trim_end_matches('0');
    assert!(plan.message.contains(&format!("\nRent: up to {rent_sol} SOL\n")), "{}", plan.message);
    assert_eq!(verify(&setup.svm, &plan.transaction).unwrap().message, plan.message);

    let sent = send_plan(&mut setup.svm, &plan, &[&setup.from]).unwrap();
    let units = units_consumed(&sent.logs, &registry::ID).unwrap();
    println!("execute with assertions, splToken.transfer: {units} CU, the plan {} CU", plan.units_consumed);

    let destination = associated_token_account(&setup.to.pubkey(), &mint);
    assert_eq!(token_amount(&setup.svm, &destination), Some(100_000_000));
}

/// Someone creates the recipient's token account, empty, after the plan. An empty account that only
/// its owner controls gets the guards of a missing one, so the plan still lands.
#[test]
fn a_recipient_token_account_created_after_the_plan_keeps_the_plan() {
    let mut setup = setup(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let mint = Keypair::new().pubkey();
    let source = associated_token_account(&setup.from.pubkey(), &mint);
    let destination = associated_token_account(&setup.to.pubkey(), &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &setup.from.pubkey(), 500_000_000).unwrap();
    let plan = plan(&setup, "splToken.transfer", &mint, 100_000_000, &setup.from.pubkey()).unwrap();

    set_token_account(&mut setup.svm, &destination, &mint, &setup.to.pubkey(), 0).unwrap();
    send_plan(&mut setup.svm, &plan, &[&setup.from]).unwrap();

    assert_eq!(token_amount(&setup.svm, &destination), Some(100_000_000));
}

/// The plan states the canonical bump of each ATA. Any other bump derives no address onchain, so
/// `execute` refuses the plan, and the signer's verifier refuses it too.
#[test]
fn refuses_a_bump_that_is_not_canonical() {
    let mut setup = setup(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let mint = Keypair::new().pubkey();
    let source = associated_token_account(&setup.from.pubkey(), &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &setup.from.pubkey(), 500_000_000).unwrap();
    let plan = plan(&setup, "splToken.transfer", &mint, 100_000_000, &setup.from.pubkey()).unwrap();
    let execute = &plan.transaction.instructions[0].data[8..];
    let canonical = ExecuteArgsView::parse(execute).unwrap().steps().next().unwrap().unwrap().bumps.to_vec();
    assert_eq!(canonical.len(), 2);

    for offset in [0, 1] {
        for change in [1u8, 255] {
            let mut bumps = canonical.clone();
            bumps[offset] = bumps[offset].wrapping_add(change);
            let wrong = with_steps(&plan, |step| StepView { bumps: &bumps, ..step }).unwrap();

            assert!(matches!(verify(&setup.svm, &wrong.transaction), Err(VerifyError::NonCanonicalBump(_))));
            let failed = send_plan(&mut setup.svm, &wrong, &[&setup.from]).unwrap_err();
            assert!(failed.is(RegistryError::RecipeRefused), "{failed}");
        }
    }

    send_plan(&mut setup.svm, &plan, &[&setup.from]).unwrap();
}

#[test]
fn verifies_a_builder_transfer_with_the_default_checks() {
    let mut setup = setup(TEST_BUILDER_TRANSFER).unwrap();
    let plan = plan(&setup, "test-builder-transfer", &Address::default(), 2 * SOL, &setup.fee_payer.pubkey()).unwrap();
    assert_eq!(verify(&setup.svm, &plan.transaction).unwrap().message, plan.message);

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.to.pubkey()), Some(2 * SOL));
}

/// The builder consumes the bumps that `execute` passes, in order. The test builder derives no
/// address, so a stated bump is left over, and the builder fails the transaction.
#[test]
fn a_builder_refuses_a_bump_that_it_does_not_use() {
    const WRONG_BUMPS: u32 = 0x5d1b_0007;
    let mut setup = setup(TEST_BUILDER_TRANSFER).unwrap();
    let plan = plan(&setup, "test-builder-transfer", &Address::default(), 2 * SOL, &setup.fee_payer.pubkey()).unwrap();
    let extra = with_steps(&plan, |step| StepView { builder_bumps: &[1, 255], ..step }).unwrap();

    let failed = send_plan(&mut setup.svm, &extra, &[&setup.fee_payer, &setup.from]).unwrap_err();
    assert_eq!(failed.custom_code(), Some(WRONG_BUMPS), "{failed}");

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();
}

/// One `execute` runs both steps, and each step evaluates its own guards.
#[test]
fn verifies_a_plan_of_two_guarded_intents() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER).unwrap();
    let fee_payer = setup.fee_payer.pubkey();
    let first = setup.published.compile(&intent(&setup, "system.token.transfer", &Address::default(), SOL), &fee_payer);
    let second =
        setup.published.compile(&intent(&setup, "system.token.transfer", &Address::default(), 2 * SOL), &fee_payer);

    let plan = prepare_intents(&setup.svm, &[&first.unwrap(), &second.unwrap()]).unwrap();
    assert_eq!(plan.transaction.instructions.len(), 1);

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.to.pubkey()), Some(3 * SOL));
}
