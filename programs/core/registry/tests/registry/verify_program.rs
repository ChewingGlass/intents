//! `begin_intent` for a program recipe: the test builder asks for one account in its first round,
//! so the plan takes two builder simulations. `begin_intent` passes that account, calls the
//! builder in hashed mode, and compares the hash with the transaction's instructions.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::Address;
use anchor_v2_testing::{Keypair, Signer};
use intents_check_call::check_call::CheckCall;
use intents_planner::Plan;
use intents_program_testing::prepare;
use intents_registry_client::{self as registry_client, IndexView};
use intents_spec::builder::pin::BuilderPin;
use intents_spec::chain::loader::program_data_slot;
use intents_spec::invocation::verify_args::VerifyArgsView;
use intents_spec::wire::{PodU16, SemverV1};
use intents_spec::AccountRole;
use registry::intent_args::BuilderRole;
use registry::RegistryError;

use crate::intents::{builder_roles, built_count, publish_transfer, spec_address, unguarded, with_verify, Published};
use crate::svm::{failure, funded, send, send_plan, svm, units_consumed, Failure, SOL};

const WRITABLE_SIGNER: BuilderRole = BuilderRole::new(AccountRole::WritableSigner);
const WRITABLE: BuilderRole = BuilderRole::new(AccountRole::Writable);

const IMPLEMENTATION: &str = include_str!("../../../../testing/test-builder/fixtures/test-builder-transfer.json");

/// `BuildError::MissingAccounts` of the builder library.
const BUILDER_MISSING_ACCOUNTS: u32 = 0x5d1b_0003;

struct Setup {
    svm: anchor_v2_testing::litesvm::LiteSVM,
    published: Published,
    fee_payer: Keypair,
    from: Keypair,
    to: Keypair,
}

fn intent(setup: &Setup, amount: u64, options: &str) -> String {
    format!(
        r#"{{
  "spec": "intents@1",
  "kind": "intent",
  "interface": "chewing.glass/token.transfer@^1",
  "implementation": "chewing.glass/test-builder-transfer@^1",
  "inputs": {{ "from": "{}", "to": "{}", "mint": "11111111111111111111111111111111", "amount": "{amount}" }},
  "options": {options}
}}"#,
        setup.from.pubkey(),
        setup.to.pubkey(),
    )
}

fn setup() -> Result<Setup, Failure> {
    let mut svm = svm()?;
    let published = publish_transfer(&mut svm, IMPLEMENTATION, true)?;
    let fee_payer = funded(&mut svm, SOL)?;
    let from = funded(&mut svm, 10 * SOL)?;

    Ok(Setup { svm, published, fee_payer, from, to: Keypair::new() })
}

/// The two-round plan, and `begin_intent` with the account of the last round when `extra` is set.
fn plan_and_verify(setup: &Setup, amount: u64, extra: bool) -> Result<Plan, Failure> {
    plan_and_verify_with_roles(setup, amount, extra, None)
}

/// `plan_and_verify`, with `roles` in place of the builder's roles in `begin_intent` when set.
fn plan_and_verify_with_roles(
    setup: &Setup,
    amount: u64,
    extra: bool,
    roles: Option<&[BuilderRole]>,
) -> Result<Plan, Failure> {
    let planned = setup.published.compile(
        &intent(setup, amount, r#"{ "assertions": false, "verifyIntent": false }"#),
        &setup.fee_payer.pubkey(),
    )?;
    let verified =
        setup.published.compile(&intent(setup, amount, r#"{ "assertions": false }"#), &setup.fee_payer.pubkey())?;
    let plan = prepare(&setup.svm, &planned).map_err(|error| failure(format!("{error}")))?;

    let builder_simulations: usize = plan.intents.iter().map(|intent| intent.builder_simulations).sum();

    if builder_simulations != 2 {
        return Err(failure(format!("the plan took {builder_simulations} builder simulations")));
    }

    let extra_accounts = if extra { vec![test_builder::EXTRA_ACCOUNT] } else { Vec::new() };
    let roles = roles.map_or_else(|| builder_roles(&plan), <[BuilderRole]>::to_vec);
    let layout = unguarded(&setup.svm, built_count(&plan), 0);
    let verify = setup.published.verify_instruction(&setup.svm, &verified, &extra_accounts, &roles, layout)?;

    Ok(with_verify(&plan, verify))
}

/// The hash covers the builder's roles, so roles that the builder did not write fail it, and a
/// count that does not match the accounts fails first.
#[test]
fn refuses_builder_roles_that_the_builder_did_not_write() {
    let mut setup = setup().unwrap();
    let lying = plan_and_verify_with_roles(&setup, 2 * SOL, true, Some(&[WRITABLE_SIGNER, WRITABLE_SIGNER])).unwrap();
    let short = plan_and_verify_with_roles(&setup, 2 * SOL, true, Some(&[WRITABLE_SIGNER])).unwrap();
    let signers = [&setup.fee_payer, &setup.from];

    let failed = send_plan(&mut setup.svm, &lying, &signers).unwrap_err();
    assert!(failed.is(RegistryError::WrongInstructionsHash), "{failed}");

    let failed = send_plan(&mut setup.svm, &short, &signers).unwrap_err();
    assert!(failed.is(RegistryError::WrongBuilderRoles), "{failed}");
}

/// `from` is a signer input, so the builder's section gives it the signer role. A claim that drops
/// that role fails the hash, also where the transaction signs `from`.
#[test]
fn refuses_a_claim_that_drops_the_signer_role_of_a_signer_input() {
    let mut setup = setup().unwrap();
    let dropped = plan_and_verify_with_roles(&setup, 2 * SOL, true, Some(&[WRITABLE, WRITABLE])).unwrap();

    let failed = send_plan(&mut setup.svm, &dropped, &[&setup.fee_payer, &setup.from]).unwrap_err();
    assert!(failed.is(RegistryError::WrongInstructionsHash), "{failed}");
}

#[test]
fn verifies_a_two_round_builder_transfer() {
    let mut setup = setup().unwrap();
    let plan = plan_and_verify(&setup, 2 * SOL, true).unwrap();

    let sent = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();
    let units = units_consumed(&sent.logs, &registry::ID).unwrap();
    println!("begin_intent, test-builder-transfer: {units} CU");

    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).map(|account| account.lamports), Some(2 * SOL));
    assert!(units < 25_000, "begin_intent used {units} CU");
}

#[test]
fn refuses_instructions_that_differ_from_the_builder() {
    let mut setup = setup().unwrap();
    let plan = plan_and_verify(&setup, 2 * SOL, true).unwrap();
    let signers = [&setup.fee_payer, &setup.from];

    let mut more = plan.clone();
    more.transaction.instructions[1].data[4..12].copy_from_slice(&(3 * SOL).to_le_bytes());
    let failed = send_plan(&mut setup.svm, &more, &signers).unwrap_err();
    assert!(failed.is(RegistryError::WrongInstructionsHash), "{failed}");

    let mut removed = plan.clone();
    removed.transaction.instructions.pop();
    let failed = send_plan(&mut setup.svm, &removed, &[&setup.fee_payer]).unwrap_err();
    assert!(failed.is(RegistryError::SpanPastEnd), "{failed}");

    assert!(setup.svm.get_account(&setup.to.pubkey()).is_none());
}

#[test]
fn the_builder_fails_without_the_accounts_of_its_last_round() {
    let mut setup = setup().unwrap();
    let plan = plan_and_verify(&setup, SOL, false).unwrap();

    let failed = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap_err();

    assert_eq!(failed.custom_code(), Some(BUILDER_MISSING_ACCOUNTS), "{failed}");
}

/// The builder hashes the rent payer's address in place of the placeholder, so an owner who also
/// pays the rent verifies.
#[test]
fn verifies_a_builder_that_names_the_rent_payer() {
    let mut setup = setup().unwrap();
    setup.fee_payer = setup.from.insecure_clone();
    let plan = plan_and_verify(&setup, 2 * SOL, true).unwrap();

    send_plan(&mut setup.svm, &plan, &[&setup.from]).unwrap();

    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).map(|account| account.lamports), Some(2 * SOL));
}

const VERSION_ONE: SemverV1 = SemverV1 { major: PodU16::new(1), minor: PodU16::new(0), patch: PodU16::new(0) };

fn register_pin(setup: &Setup, authority: &Keypair, deployment_slot: u64) -> Result<Instruction, Failure> {
    let accounts = &setup.published.accounts;
    let approval = registry_client::Approval {
        authority: spec_address(&authority.pubkey()),
        organization: spec_address(&setup.published.organization.address),
        interface_index: spec_address(&accounts.interface_index),
        implementation_index: spec_address(&accounts.implementation_index),
    };
    let pin = BuilderPin { program: spec_address(&test_builder::ID), deployment_slot };
    let instruction = approval
        .set_builder_pin(&approval.authority, &VERSION_ONE, &spec_address(&accounts.implementation_version), pin)
        .map_err(|error| failure(error.to_string()))?;
    let accounts = instruction
        .accounts
        .into_iter()
        .map(|meta| AccountMeta {
            pubkey: Address::new_from_array(meta.address.0),
            is_signer: meta.role.signer(),
            is_writable: meta.role.writable(),
        })
        .collect();

    Ok(Instruction { program_id: registry::ID, accounts, data: instruction.data })
}

fn prepare_verified(setup: &Setup, amount: u64) -> Result<Plan, Failure> {
    let documents =
        setup.published.compile(&intent(setup, amount, r#"{ "assertions": false }"#), &setup.fee_payer.pubkey())?;

    prepare(&setup.svm, &documents).map_err(|error| failure(error.to_string()))
}

#[test]
fn an_approved_builder_pin_checks_the_deployment_before_the_builder_runs() {
    let mut setup = setup().unwrap();
    let program_data = registry_client::builder_program_data_address(&spec_address(&test_builder::ID)).unwrap();
    let address = Address::new_from_array(program_data.0);
    let mut data_account = setup.svm.get_account(&address).unwrap();
    let slot = program_data_slot(&data_account.data).unwrap();
    setup.svm.warp_to_slot(slot.saturating_add(1));

    let without_pin_data = plan_and_verify(&setup, SOL, true).unwrap();
    let unauthorized = register_pin(&setup, &setup.fee_payer, slot).unwrap();
    let error = send(&mut setup.svm, &[unauthorized], &[&setup.fee_payer]).unwrap_err();
    assert!(error.is(RegistryError::WrongAuthority), "{error}");

    let authority = &setup.published.organization.authority;
    let pin = register_pin(&setup, authority, slot).unwrap();
    send(&mut setup.svm, &[pin], &[authority]).unwrap();
    let index = setup.svm.get_account(&setup.published.accounts.implementation_index).unwrap();
    let expected_pin = BuilderPin { program: spec_address(&test_builder::ID), deployment_slot: slot };
    assert_eq!(IndexView::parse(&index.data).unwrap().builder_pin(&VERSION_ONE), Some(expected_pin));

    let signers = [&setup.fee_payer, &setup.from];
    let missing = send_plan(&mut setup.svm, &without_pin_data, &signers).unwrap_err();
    assert!(missing.is(RegistryError::BuilderDeployment), "{missing}");

    let accepted = prepare_verified(&setup, SOL).unwrap();
    let begin = &accepted.transaction.instructions[accepted.intents[0].verify.unwrap()];
    assert_eq!(begin.accounts.last().unwrap().address, program_data);
    assert_eq!(VerifyArgsView::parse(&begin.data).unwrap().nested.accounts(), Ok(1));
    let inner = CheckCall::from_plan(&accepted, &[], &spec_address(&setup.from.pubkey())).unwrap();
    assert_eq!(inner.accounts.last().unwrap().address, program_data);
    send_plan(&mut setup.svm, &accepted, &signers).unwrap();

    let stale = prepare_verified(&setup, 2 * SOL).unwrap();
    let new_slot = slot.saturating_add(2);
    data_account.data[4..12].copy_from_slice(&new_slot.to_le_bytes());
    setup.svm.set_account(address, data_account).unwrap();
    setup.svm.warp_to_slot(new_slot.saturating_add(1));
    let error = send_plan(&mut setup.svm, &stale, &signers).unwrap_err();
    assert!(error.is(RegistryError::BuilderDeployment), "{error}");
    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).unwrap().lamports, SOL);

    let replacement = register_pin(&setup, authority, new_slot).unwrap();
    let error = send(&mut setup.svm, &[replacement], &[authority]).unwrap_err();
    assert!(error.is(RegistryError::BuilderPinExists), "{error}");
}
