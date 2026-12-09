//! Plans with the default onchain checks: `begin_intent`, which writes the guards, and
//! `end_intent`, which evaluates them after the span.

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Signer};
use registry::RegistryError;
use sdp_intents_planner::{Plan, VerifyError};
use sdp_intents_program_testing::{definitions, endpoints, prepare, prepare_intents, verify};

use crate::intents::{publish_transfer, spec_address, Published};
use crate::svm::{failure, funded, send_plan, svm, units_consumed, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount};

const TEST_BUILDER_TRANSFER: &str = include_str!("../../../test-builder/fixtures/test-builder-transfer.json");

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
  "spec": "sdp-intents@1.0",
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

fn assert_count(plan: &Plan) -> usize {
    let asserts = |instruction: &&sdp_intents_planner::Instruction| {
        instruction.program == spec_address(&registry::ID) && instruction.data == sdp_intents_spec::ASSERT_INTENT
    };

    plan.transaction.instructions.iter().filter(asserts).count()
}

fn lamports(svm: &LiteSVM, address: &Address) -> Option<u64> {
    svm.get_account(address).map(|account| account.lamports)
}

/// The sender's and the recipient's lamports are the guarded values, and `end_intent` ends the
/// segment. The sender's transfer funds the new recipient, so the message states no rent.
#[test]
fn verifies_a_sol_transfer_with_the_default_checks() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER).unwrap();
    let plan = plan(&setup, "system.token.transfer", &Address::default(), 2 * SOL, &setup.fee_payer.pubkey()).unwrap();

    assert_eq!(assert_count(&plan), 1);
    assert_eq!(plan.transaction.instructions.len(), 3);
    assert!(!plan.message.contains("Checked:"), "a fully checked intent states no checks: {}", plan.message);

    let sent = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();
    let units = units_consumed(&sent.logs, &registry::ID).unwrap();
    println!("verify_intent with assertions, system.token.transfer: {units} CU, the plan {} CU", plan.units_consumed);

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
    assert_eq!(assert_count(&plan), 1);
    let rent_sol = format!("0.{rent:09}");
    let rent_sol = rent_sol.trim_end_matches('0');
    assert!(plan.message.contains(&format!("\nRent: up to {rent_sol} SOL\n")), "{}", plan.message);
    assert_eq!(verify(&setup.svm, &plan.transaction).unwrap().message, plan.message);

    let sent = send_plan(&mut setup.svm, &plan, &[&setup.from]).unwrap();
    let units = units_consumed(&sent.logs, &registry::ID).unwrap();
    println!("verify_intent with assertions, splToken.transfer: {units} CU, the plan {} CU", plan.units_consumed);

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

/// An instruction outside the span writes the recipient, which the span names readonly for its
/// token account. The span can then write the recipient too, so `begin_intent` guards it, and the
/// plan, which guards less, fails (F1).
#[test]
fn guards_an_account_that_an_instruction_outside_the_span_makes_writable() {
    let mut setup = setup(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let mint = Keypair::new().pubkey();
    let source = associated_token_account(&setup.from.pubkey(), &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &setup.from.pubkey(), 500_000_000).unwrap();
    setup.svm.airdrop(&setup.to.pubkey(), SOL).unwrap();
    let plan = plan(&setup, "splToken.transfer", &mint, 100_000_000, &setup.from.pubkey()).unwrap();

    let to_recipient = crate::intents::system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), 1);
    let written = crate::intents::around(&plan, to_recipient.clone(), to_recipient);
    let failed = send_plan(&mut setup.svm, &written, &[&setup.from]).unwrap_err();

    assert!(failed.is(RegistryError::WrongGuardedAccounts), "{failed}");
}

/// The plan states the canonical bump of each ATA. Any other bump derives no address onchain, so
/// `begin_intent` refuses the plan, and the signer's verifier refuses it too.
#[test]
fn refuses_a_bump_that_is_not_canonical() {
    let mut setup = setup(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let mint = Keypair::new().pubkey();
    let source = associated_token_account(&setup.from.pubkey(), &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &setup.from.pubkey(), 500_000_000).unwrap();
    let plan = plan(&setup, "splToken.transfer", &mint, 100_000_000, &setup.from.pubkey()).unwrap();
    let verify_position = plan.intents[0].verify.unwrap();
    // The layout is 19 bytes, and the empty flow context and the empty witnesses 4 each. Before them are the
    // empty builder bumps, 4 bytes, then the two bumps.
    let first_bump = plan.transaction.instructions[verify_position].data.len() - 4 - 4 - 19 - 4 - 2;

    for offset in [0, 1] {
        for change in [1u8, 255] {
            let mut wrong = plan.clone();
            let bump = &mut wrong.transaction.instructions[verify_position].data[first_bump + offset];
            *bump = bump.wrapping_add(change);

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

/// The builder consumes the bumps that `begin_intent` passes, in order. The test builder derives no
/// address, so a stated bump is left over, and the builder fails the transaction.
#[test]
fn a_builder_refuses_a_bump_that_it_does_not_use() {
    const WRONG_BUMPS: u32 = 0x5d1b_0007;
    let mut setup = setup(TEST_BUILDER_TRANSFER).unwrap();
    let plan = plan(&setup, "test-builder-transfer", &Address::default(), 2 * SOL, &setup.fee_payer.pubkey()).unwrap();
    let verify_position = plan.intents[0].verify.unwrap();

    let mut extra = plan.clone();
    let data = &mut extra.transaction.instructions[verify_position].data;
    // The empty builder bumps, a 4-byte length, come before the layout, the empty flow context, and the empty witnesses.
    let builder_bumps = data.len() - 4 - 4 - 19 - 4;
    let layout = data.split_off(builder_bumps + 4);
    data.truncate(builder_bumps);
    data.extend([&1u32.to_le_bytes()[..], &[255], &layout].concat());

    let failed = send_plan(&mut setup.svm, &extra, &[&setup.fee_payer, &setup.from]).unwrap_err();
    assert_eq!(failed.custom_code(), Some(WRONG_BUMPS), "{failed}");

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();
}

/// Each segment writes and evaluates its own guards. The first `end_intent` closes the fee
/// payer's snapshot before the second `begin_intent` creates it again.
#[test]
fn verifies_a_plan_of_two_guarded_intents() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER).unwrap();
    let fee_payer = setup.fee_payer.pubkey();
    let first = setup.published.compile(&intent(&setup, "system.token.transfer", &Address::default(), SOL), &fee_payer);
    let second =
        setup.published.compile(&intent(&setup, "system.token.transfer", &Address::default(), 2 * SOL), &fee_payer);

    let plan = prepare_intents(&setup.svm, &[&first.unwrap(), &second.unwrap()]).unwrap();
    assert_eq!(assert_count(&plan), 2);

    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();

    assert_eq!(lamports(&setup.svm, &setup.to.pubkey()), Some(3 * SOL));
}

/// `begin_intent` requires `end_intent` with the fee payer's snapshot right after the span, and
/// refuses a span instruction that names the snapshot, which could pass it to the registry by CPI.
#[test]
fn refuses_a_segment_without_its_assert() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER).unwrap();
    let plan = plan(&setup, "system.token.transfer", &Address::default(), 2 * SOL, &setup.fee_payer.pubkey()).unwrap();
    let signers = [&setup.fee_payer, &setup.from];
    let span = plan.intents[0].span.clone();

    let mut unasserted = plan.clone();
    unasserted.transaction.instructions.remove(span.end);
    let failed = send_plan(&mut setup.svm, &unasserted, &signers).unwrap_err();
    assert!(failed.is(RegistryError::SpanPastEnd), "{failed}");

    let mut elsewhere = plan.clone();
    elsewhere.transaction.instructions[span.end].accounts[1].address = spec_address(&Keypair::new().pubkey());
    let failed = send_plan(&mut setup.svm, &elsewhere, &signers).unwrap_err();
    assert!(failed.is(RegistryError::WrongAssert), "{failed}");

    let mut named = plan.clone();
    let mut naming = named.transaction.instructions[span.start].clone();
    naming.accounts.push(endpoints::instruction(&plan.transaction.instructions[span.end]).accounts[1]);
    named.transaction.instructions[span.start] = naming;
    let failed = send_plan(&mut setup.svm, &named, &signers).unwrap_err();
    assert!(failed.is(RegistryError::ScratchInSpan), "{failed}");

    assert!(setup.svm.get_account(&setup.to.pubkey()).is_none());
}

/// The guarded accounts at the end of `begin_intent` must be the accounts that the span can
/// change.
#[test]
fn refuses_guarded_accounts_that_the_span_does_not_change() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER).unwrap();
    let mut plan =
        plan(&setup, "system.token.transfer", &Address::default(), 2 * SOL, &setup.fee_payer.pubkey()).unwrap();
    let verify = plan.intents[0].verify.unwrap();

    plan.transaction.instructions[verify].accounts.last_mut().unwrap().address = spec_address(&Keypair::new().pubkey());
    let failed = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap_err();

    assert!(failed.is(RegistryError::WrongGuardedAccounts), "{failed}");
}

/// With `begin_intent` off, the intent has no guards: the plan holds only the built instructions.
#[test]
fn an_intent_without_verify_intent_has_no_guards() {
    let setup = setup(definitions::SYSTEM_TRANSFER).unwrap();
    let text = intent(&setup, "system.token.transfer", &Address::default(), 2 * SOL).replace(
        r#""amount": "2000000000" }"#,
        r#""amount": "2000000000" },
  "options": { "verifyIntent": false }"#,
    );
    let documents = setup.published.compile(&text, &setup.fee_payer.pubkey()).unwrap();
    let plan = prepare(&setup.svm, &documents).unwrap();

    assert_eq!(plan.intents[0].verify, None);
    assert_eq!(assert_count(&plan), 0);
    assert_eq!(plan.transaction.instructions.len(), 1);
}
