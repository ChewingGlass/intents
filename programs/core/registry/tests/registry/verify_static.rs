//! `execute` of static recipes as the planner plans it. The registry builds each step from its
//! intent, so the tests change the accounts, the documents and the supplied instructions.

use anchor_lang::prelude::ProgramError;
use anchor_lang::Address;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::Plan;
use intents_program_testing::{definitions, prepare};
use intents_spec::invocation::execute_args::{ExecuteArgsView, StepView};
use intents_spec::AccountRole;
use registry::RegistryError;

use crate::client::system_program;
use crate::execute::Transfer;
use crate::intents::{publish_transfer, spec_address, system_transfer, with_steps};
use crate::svm::{failure, send_plan, svm, units_consumed, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount};

/// The positions of the remaining accounts start after the fee payer, the rent payer and System.
const FIXED_ACCOUNTS: usize = 3;

/// The keys are fixed, because the bump search of each address that derives from them changes the CU.
pub(crate) fn setup(implementation: &'static str, approve: bool) -> Result<Transfer, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, implementation, approve)?;
    let [fee_payer, from, to] = [0x51, 0x52, 0x53].map(|seed| Keypair::new_from_array([seed; 32]));
    for (wallet, lamports) in [(&fee_payer, SOL), (&from, 10 * SOL)] {
        svm.airdrop(&wallet.pubkey(), lamports).map_err(|failed| failure(format!("{:?}", failed.err)))?;
    }

    Ok(Transfer { svm, published, fee_payer, from, to })
}

/// The planner's plan of the intent: one `execute`.
pub(crate) fn plan(setup: &Transfer, implementation: &str, mint: &Address, amount: u64) -> Result<Plan, Failure> {
    let text = setup.intent(implementation, mint, amount);
    let documents = setup.published.compile(&text, &setup.fee_payer.pubkey())?;

    prepare(&setup.svm, &documents).map_err(|error| failure(format!("{error}")))
}

/// The account positions of the plan's one step.
fn step_accounts(plan: &Plan) -> Result<Vec<u8>, Failure> {
    let unparsed = |error: intents_spec::SpecError| failure(format!("{error:?}"));
    let execute = plan.transaction.instructions.first().ok_or_else(|| failure("no execute".into()))?;
    let data = execute.data.strip_prefix(&intents_spec::EXECUTE[..]).ok_or_else(|| failure("not execute".into()))?;
    let args = ExecuteArgsView::parse(data).map_err(unparsed)?;

    args.steps.first().map(|step| step.accounts.to_vec()).ok_or_else(|| failure("no step".into()))
}

/// The position of `address` among the remaining accounts.
fn position_of(plan: &Plan, address: &Address) -> Result<u8, Failure> {
    let execute = plan.transaction.instructions.first().ok_or_else(|| failure("no execute".into()))?;
    let found = execute
        .accounts
        .iter()
        .skip(FIXED_ACCOUNTS)
        .position(|meta| meta.address == spec_address(address))
        .ok_or_else(|| failure("absent".into()))?;

    u8::try_from(found).map_err(|error| failure(error.to_string()))
}

#[test]
fn verifies_a_system_transfer() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER, true).unwrap();
    let plan = plan(&setup, "system.token.transfer", &system_program(), 2 * SOL).unwrap();

    let sent = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();
    let units = units_consumed(&sent.logs, &registry::ID).unwrap();
    println!("execute, system.token.transfer: {units} CU");

    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).map(|account| account.lamports), Some(2 * SOL));
    assert!(units < 30_000, "execute used {units} CU");
}

/// `execute` reads only its own accounts, so the instructions before and after it do not change
/// what it checks, and the transaction lands.
#[test]
fn verifies_a_span_between_unverified_instructions() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER, true).unwrap();
    let mut plan = plan(&setup, "system.token.transfer", &system_program(), 2 * SOL).unwrap();
    let fee_payer = setup.fee_payer.pubkey();
    let from = setup.from.pubkey();

    plan.transaction.instructions.insert(0, system_transfer(&from, &fee_payer, 1));
    plan.transaction.instructions.push(system_transfer(&from, &setup.to.pubkey(), SOL));
    send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();

    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).map(|account| account.lamports), Some(3 * SOL));
}

/// Only an approved static recipe or the registry's own builder emits a registry instruction. A
/// remote step whose programs include the registry still cannot supply one.
#[test]
fn only_a_trusted_build_emits_an_administration_call() {
    let listing_registry = crate::verify_remote::IMPLEMENTATION.replace(
        r#""invokesOnly": ["11111111111111111111111111111111"]"#,
        &format!(r#""invokesOnly": ["11111111111111111111111111111111", "{}"]"#, registry::ID),
    );
    let mut setup = Transfer::new(Box::leak(listing_registry.into_boxed_str())).unwrap();
    let text = setup.intent("remote-transfer", &system_program(), SOL);
    let transfer = system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
    let narrow = registry::instruction::UpdateScope {
        update: registry::ScopeUpdate::Narrow(registry::NarrowScopeArgs { remove: Vec::new(), replace: Vec::new() }),
    };
    let administration = intents_planner::Instruction {
        program: spec_address(&registry::ID),
        data: anchor_lang::InstructionData::data(&narrow),
        ..system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), 0)
    };
    let step = setup.supplied_step(&text, vec![transfer, administration], true).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::RegistryInstructionInSpan), "{failed}");
    assert!(setup.svm.get_account(&setup.to.pubkey()).is_none());
}

/// No intent option waives approval (F44), so an unapproved implementation never passes.
#[test]
fn refuses_an_unapproved_implementation() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER, false).unwrap();
    let step = setup.step("system.token.transfer", &system_program(), SOL).unwrap();
    let bundle = setup.bundle(&[step]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();
    assert!(failed.is(RegistryError::NotApproved), "{failed}");

    let unapproved = setup
        .intent("system.token.transfer", &system_program(), SOL)
        .replace("\"inputs\"", "\"options\": { \"allowUnapproved\": true },\n  \"inputs\"");
    assert!(setup.published.compile(&unapproved, &setup.fee_payer.pubkey()).is_err());
}

/// The intent names the implementation version but not the interface version, so `execute` takes
/// only the interface version that the implementation's range resolves to under the head.
#[test]
fn refuses_an_interface_version_other_than_the_one_under_the_head() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER, true).unwrap();
    let plan = plan(&setup, "system.token.transfer", &system_program(), SOL).unwrap();
    let newer = definitions::TOKEN_TRANSFER.replace(r#""version": "1.1.0""#, r#""version": "1.2.0""#);
    let newer = crate::intents::catalog(&setup.published.organization).compile_interface(&newer).unwrap().bytes.clone();
    setup.published.organization.publish_head(&mut setup.svm, "token.transfer", &newer).unwrap();

    let failed = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap_err();
    assert!(failed.is(RegistryError::InterfaceNotResolved), "{failed}");
}

/// The step's accounts must fit the intent: an unsigned fee payer, a recipient that the intent does
/// not name, and swapped document accounts each fail.
#[test]
fn refuses_payer_registry_and_implementation_accounts_that_do_not_fit_the_intent() {
    let mut setup = setup(definitions::SYSTEM_TRANSFER, true).unwrap();
    let plan = plan(&setup, "system.token.transfer", &system_program(), SOL).unwrap();
    let signers = [&setup.fee_payer, &setup.from];

    let mut unsigned_fee_payer = plan.clone();
    let to = intents_planner::AccountMeta { address: spec_address(&setup.to.pubkey()), role: AccountRole::Writable };
    unsigned_fee_payer.transaction.instructions[0].accounts[0] = to;
    let failed = send_plan(&mut setup.svm, &unsigned_fee_payer, &signers).unwrap_err();
    assert!(failed.error.contains("MissingRequiredSignature"), "{failed}");

    let accounts = step_accounts(&plan).unwrap();
    let recipient = position_of(&plan, &setup.to.pubkey()).unwrap();
    let interface_index = position_of(&plan, &setup.published.accounts.interface_index).unwrap();
    let other_recipient =
        accounts.iter().map(|position| if *position == recipient { interface_index } else { *position }).collect();
    let mut swapped_indexes = accounts.clone();
    swapped_indexes.swap(0, 1);
    let mut swapped_versions = accounts;
    swapped_versions.swap(2, 3);
    let cases = [
        (other_recipient, RegistryError::WrongRecipeAccount.into()),
        (swapped_indexes, RegistryError::WrongIndexKind.into()),
        (swapped_versions, ProgramError::InvalidAccountData),
    ];
    for (changed, error) in cases {
        let changed_plan = with_steps(&plan, |step| StepView { accounts: &changed, ..step }).unwrap();
        let failed = send_plan(&mut setup.svm, &changed_plan, &signers).unwrap_err();
        assert!(failed.is(error), "{failed}");
    }

    assert!(setup.svm.get_account(&setup.to.pubkey()).is_none());
}

/// An SPL Token mint, the sender's token account, and the receiver's token account address.
struct TokenAccounts {
    mint: Address,
    source: Address,
    destination: Address,
}

fn token_accounts(setup: &mut Transfer) -> Result<TokenAccounts, Failure> {
    let mint = Keypair::new_from_array([0x54; 32]).pubkey();
    let source = associated_token_account(&setup.from.pubkey(), &mint);
    set_mint(&mut setup.svm, &mint, 6)?;
    set_token_account(&mut setup.svm, &source, &mint, &setup.from.pubkey(), 500_000_000)?;

    Ok(TokenAccounts { mint, source, destination: associated_token_account(&setup.to.pubkey(), &mint) })
}

#[test]
fn verifies_an_spl_token_transfer() {
    let mut setup = setup(definitions::SPL_TOKEN_TRANSFER, true).unwrap();
    let tokens = token_accounts(&mut setup).unwrap();
    let plan = plan(&setup, "splToken.transfer", &tokens.mint, 100_000_000).unwrap();

    let sent = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();
    let units = units_consumed(&sent.logs, &registry::ID).unwrap();
    println!("execute, splToken.transfer: {units} CU");

    assert_eq!(token_amount(&setup.svm, &tokens.destination), Some(100_000_000));
    assert_eq!(token_amount(&setup.svm, &tokens.source), Some(400_000_000));
    assert!(units < 70_000, "execute used {units} CU");
}

/// The sender pays the fee, so it is the transaction's fee payer and the transfer's authority. The
/// text names no payer other than the sender.
#[test]
fn verifies_an_spl_token_transfer_whose_sender_pays_the_fee() {
    let mut setup = setup(definitions::SPL_TOKEN_TRANSFER, true).unwrap();
    setup.fee_payer = setup.from.insecure_clone();
    let tokens = token_accounts(&mut setup).unwrap();
    let plan = plan(&setup, "splToken.transfer", &tokens.mint, 100_000_000).unwrap();
    let fee_line = plan.message.lines().find(|line| line.starts_with("Fee: ")).unwrap_or_default();
    assert!(fee_line.ends_with(" SOL"), "the text names no payer other than the sender: {}", plan.message);

    send_plan(&mut setup.svm, &plan, &[&setup.from]).unwrap();

    assert_eq!(token_amount(&setup.svm, &tokens.destination), Some(100_000_000));
}

/// A sender that pays its own fee is named as the transfer's authority. Rule 5 allows a payer that
/// is a signer input. The destination exists, so the transaction creates no account.
#[test]
fn a_sender_that_pays_its_own_fee_sends_to_an_existing_account() {
    let mut setup = setup(definitions::SPL_TOKEN_TRANSFER, true).unwrap();
    setup.fee_payer = setup.from.insecure_clone();
    let tokens = token_accounts(&mut setup).unwrap();
    set_token_account(&mut setup.svm, &tokens.destination, &tokens.mint, &setup.to.pubkey(), 0).unwrap();

    let plan = plan(&setup, "splToken.transfer", &tokens.mint, 100_000_000).unwrap();
    send_plan(&mut setup.svm, &plan, &[&setup.from]).unwrap();

    assert_eq!(token_amount(&setup.svm, &tokens.destination), Some(100_000_000));
}
