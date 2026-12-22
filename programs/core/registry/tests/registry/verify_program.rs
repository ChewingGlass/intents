//! `execute` of a program recipe: the test builder asks for one account in its first round, so the
//! plan takes two builder simulations. `execute` passes that account, calls the builder, and runs
//! what it returns.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::Address;
use anchor_v2_testing::{Keypair, Signer};
use intents_planner::Plan;
use intents_program_testing::prepare;
use intents_registry_client::{self as registry_client, IndexView};
use intents_spec::builder::pin::BuilderPin;
use intents_spec::chain::loader::program_data_slot;
use intents_spec::invocation::execute_args::ExecuteArgsView;
use intents_spec::wire::{Checked, PodU16, SemverV1};
use intents_spec::{AccountV1, AddressSource, Implementation, Index, ValueRef, VERSION_HEADER_LEN};
use registry::RegistryError;

use crate::client::system_program;
use crate::execute::{TestStep, Transfer};
use crate::intents::spec_address;
use crate::svm::{failure, send, send_plan, units_consumed, Failure, SOL};

const IMPLEMENTATION: &str = include_str!("../../../../testing/test-builder/fixtures/test-builder-transfer.json");
const NAME: &str = "test-builder-transfer";

/// `BuildError::MissingAccounts` of the builder library.
const BUILDER_MISSING_ACCOUNTS: u32 = 0x5d1b_0003;

type Setup = Transfer;

fn setup() -> Result<Setup, Failure> {
    Transfer::new(IMPLEMENTATION)
}

/// The planner's plan of a transfer of `amount`, after its two builder simulations.
fn prepare_verified(setup: &Setup, amount: u64) -> Result<Plan, Failure> {
    let text = setup.intent(NAME, &system_program(), amount);
    let documents = setup.published.compile(&text, &setup.fee_payer.pubkey())?;
    let plan = prepare(&setup.svm, &documents).map_err(|error| failure(error.to_string()))?;
    let builder_simulations: usize = plan.intents.iter().map(|intent| intent.builder_simulations).sum();

    match builder_simulations {
        2 => Ok(plan),
        other => Err(failure(format!("the plan took {other} builder simulations"))),
    }
}

#[test]
fn verifies_a_two_round_builder_transfer() {
    let mut setup = setup().unwrap();
    let plan = prepare_verified(&setup, 2 * SOL).unwrap();

    let sent = send_plan(&mut setup.svm, &plan, &[&setup.fee_payer, &setup.from]).unwrap();
    let units = units_consumed(&sent.logs, &registry::ID).unwrap();
    println!("execute, test-builder-transfer: {units} CU");

    assert_eq!(setup.svm.get_account(&setup.to.pubkey()).map(|account| account.lamports), Some(2 * SOL));
    assert!(units < 40_000, "execute used {units} CU");
}

/// A program step runs what its builder returns, so a step that supplies instructions fails.
#[test]
fn refuses_instructions_that_differ_from_the_builder() {
    let mut setup = setup().unwrap();
    let text = setup.intent(NAME, &system_program(), 2 * SOL);
    let more = crate::intents::system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), 3 * SOL);
    let step = setup.supplied_step(&text, vec![more], true).unwrap();
    let step = TestStep { extra_accounts: vec![spec_address(&test_builder::EXTRA_ACCOUNT)], ..step };
    let bundle = setup.bundle(&[step]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::WrongRecipeKind), "{failed}");
    assert!(setup.svm.get_account(&setup.to.pubkey()).is_none());
}

/// The builder returns a System transfer. A build with no `invokesOnly` may call System always.
#[test]
fn refuses_a_builder_call_that_invokes_only_does_not_list() {
    let memo_only = IMPLEMENTATION.replacen(
        r#""recipe": {"#,
        r#""postConditions": [{ "invokesOnly": ["MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr"] }],
  "recipe": {"#,
        1,
    );
    let mut setup = Transfer::new(Box::leak(memo_only.into_boxed_str())).unwrap();
    let text = setup.intent(NAME, &system_program(), SOL);
    let transfer = crate::intents::system_transfer(&setup.from.pubkey(), &setup.to.pubkey(), SOL);
    let step = setup.supplied_step(&text, vec![transfer], false).unwrap();
    let step = TestStep { extra_accounts: vec![spec_address(&test_builder::EXTRA_ACCOUNT)], ..step };
    let bundle = setup.bundle(&[step]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::ProgramNotListed), "{failed}");
}

#[test]
fn the_builder_fails_without_the_accounts_of_its_last_round() {
    let mut setup = setup().unwrap();
    let step = setup.step(NAME, &system_program(), SOL).unwrap();
    let bundle = setup.bundle(&[TestStep { extra_accounts: Vec::new(), ..step }]).unwrap();

    let failed = setup.send(&bundle).unwrap_err();

    assert_eq!(failed.custom_code(), Some(BUILDER_MISSING_ACCOUNTS), "{failed}");
}

/// The builder writes the rent payer's address in place of the placeholder, so an owner who also
/// pays the rent verifies.
#[test]
fn verifies_a_builder_that_names_the_rent_payer() {
    let mut setup = setup().unwrap();
    setup.fee_payer = setup.from.insecure_clone();
    let plan = prepare_verified(&setup, 2 * SOL).unwrap();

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

/// The registry compares each pin with the builder that the document names, so it refuses a pin of a
/// builder that has no static address.
#[test]
fn refuses_a_pin_of_a_builder_with_no_static_address() {
    let mut setup = setup().unwrap();
    let address = setup.published.accounts.implementation_version;
    let published = setup.svm.get_account(&address).unwrap();
    let document = Implementation::parse_published(&published.data[VERSION_HEADER_LEN..]).unwrap();
    let program = document.instructions().unwrap()[0].program;
    let named = document.accounts().unwrap()[usize::from(program)];
    let mut windows = published.data.windows(size_of::<AccountV1>());
    let at = windows.position(|bytes| bytes == bytemuck::bytes_of(&named)).unwrap();

    for value in [ValueRef::ImplementationAddress(Index::new(0)), ValueRef::Input(Index::new(0))] {
        let edited = AccountV1 { address: Checked::new(AddressSource::value(value)), ..named };
        let mut version = published.clone();
        version.data[at..at + size_of::<AccountV1>()].copy_from_slice(bytemuck::bytes_of(&edited));
        setup.svm.set_account(address, version).unwrap();

        let authority = &setup.published.organization.authority;
        let pin = register_pin(&setup, authority, 0).unwrap();
        let refused = send(&mut setup.svm, &[pin], &[authority]).unwrap_err();
        assert!(refused.is(RegistryError::BadDocument), "{value:?}: {refused}");
    }
}

#[test]
fn an_approved_builder_pin_checks_the_deployment_before_the_builder_runs() {
    let mut setup = setup().unwrap();
    let program_data = registry_client::builder_program_data_address(&spec_address(&test_builder::ID)).unwrap();
    let address = Address::new_from_array(program_data.0);
    let mut data_account = setup.svm.get_account(&address).unwrap();
    let slot = program_data_slot(&data_account.data).unwrap();
    setup.svm.warp_to_slot(slot.saturating_add(1));

    let without_pin_data = prepare_verified(&setup, SOL).unwrap();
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
    let execute = &accepted.transaction.instructions[accepted.intents[0].verify.unwrap()];
    assert!(execute.accounts.iter().any(|meta| meta.address == program_data));
    let step = ExecuteArgsView::parse(&execute.data[8..]).unwrap().steps[0];
    assert!(step.nested_calls.is_empty());
    assert_eq!(step.builder_program_data.get(), 1);
    let last = step.accounts.last().map(|position| usize::from(*position) + 3);
    assert_eq!(last.and_then(|position| execute.accounts.get(position)).map(|meta| meta.address), Some(program_data));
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
