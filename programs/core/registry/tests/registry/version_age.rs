//! The minimum version age of a scope. A step runs only versions that were released at least the
//! minimum before now, and the caret range of an interface resolves to the newest one of them. A
//! version is released by its publish, its approval, and the head move that reaches it. A version
//! waits in unix seconds, and a builder deploy waits in slots.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the fixtures panic like the tests that call them"
)]

use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::Signer;
use intents_planner::{AccountMeta, PlanError, PlanRequest};
use intents_program_testing::{definitions, prepare_request};
use intents_spec::registry::checks::BundleForm;
use intents_spec::wire::{DocumentKind, SemverV1};
use intents_spec::{AccountRole, Implementation, VERSION_HEADER_LEN};
use registry::{MinimumAgeArgs, RegistryError, ScopeUpdate};

use crate::check_render::Rendered;
use crate::client::{system_program, version, Approval, IndexChange};
use crate::execute::{change_own_scope, BundleTerms, TestStep, Transfer};
use crate::flows::{interface_document, INTERFACE};
use crate::follows::follow;
use crate::intents::spec_address;
use crate::svm::{funded, send, send_plan, units_consumed, Failure, SOL};
use crate::vector::own_scope;

/// The minimums of the scopes in these tests. A text that a test signs before it waits has a window
/// of 60 seconds, which holds the start and the moment that a release at the start is old enough.
pub const MINIMUM: MinimumAgeArgs = MinimumAgeArgs { version_seconds: 20, builder_slots: 500 };
pub const NO_MINIMUM: MinimumAgeArgs = MinimumAgeArgs { version_seconds: 0, builder_slots: 0 };

/// The Clock's slot and unix time.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub slot: u64,
    pub unix_time: i64,
}

impl Moment {
    pub fn now(svm: &LiteSVM) -> Self {
        let clock = svm.get_sysvar::<solana_clock::Clock>();

        Self { slot: clock.slot, unix_time: clock.unix_timestamp }
    }

    pub fn later(self, seconds: u64, slots: u64) -> Self {
        Self { slot: self.slot + slots, unix_time: self.unix_time + i64::try_from(seconds).unwrap() }
    }

    /// One second and one slot before `self`.
    fn just_before(self) -> Self {
        Self { slot: self.slot - 1, unix_time: self.unix_time - 1 }
    }

    pub fn set(self, svm: &mut LiteSVM) {
        let mut clock = svm.get_sysvar::<solana_clock::Clock>();
        clock.slot = self.slot;
        clock.unix_timestamp = self.unix_time;
        svm.set_sysvar(&clock);
    }
}

/// The Clock at which a test sets the minimum, after the fixture released every version, and the
/// first Clock at which a version and a deploy released at the start are old enough.
#[derive(Clone, Copy)]
pub struct Moments {
    pub start: Moment,
    pub old_enough: Moment,
}

/// `from` binds an own scope that admits `solana.org`, with the minimums of `MINIMUM`, from the
/// first Clock at which every release of the fixture is old enough.
pub fn aged(setup: &mut Transfer) -> Moments {
    own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
    if setup.svm.get_account(&own_scope::address(&setup.from.pubkey())).is_none() {
        own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    }

    let start = Moment::now(&setup.svm).later(MINIMUM.version_seconds, 10_000);
    start.set(&mut setup.svm);
    change_own_scope(&mut setup.svm, &setup.from, ScopeUpdate::SetMinimumVersionAge(MINIMUM), &[]).unwrap();

    Moments { start, old_enough: start.later(MINIMUM.version_seconds, MINIMUM.builder_slots) }
}

struct AgedTransfer {
    setup: Transfer,
    moments: Moments,
}

fn aged_transfer(implementation: &'static str) -> AgedTransfer {
    let mut setup = Transfer::new(implementation).unwrap();
    let moments = aged(&mut setup);

    AgedTransfer { setup, moments }
}

fn transfer(setup: &mut Transfer, terms: &BundleTerms) -> Result<(), Failure> {
    let step = setup.step("system.token.transfer", &system_program(), SOL)?;
    let bundle = setup.bundle_with(&[step], terms)?;

    setup.send(&bundle)
}

fn declared(setup: &Transfer) -> BundleTerms {
    BundleTerms { principal: Some(setup.from.pubkey()), ..BundleTerms::default() }
}

/// The approval of the published implementation, and the version that it approves.
struct ImplementationApproval {
    approval: Approval,
    version: SemverV1,
}

fn implementation_approval(setup: &Transfer) -> ImplementationApproval {
    let accounts = &setup.published.accounts;
    let account = setup.svm.get_account(&accounts.implementation_version).unwrap();
    let version = Implementation::parse_published(&account.data[VERSION_HEADER_LEN..]).unwrap().id().version;
    let approval = setup.published.organization.approval(&accounts.interface_index, &accounts.implementation_index);

    ImplementationApproval { approval, version }
}

/// Unapproves and approves the implementation version again, at the current Clock.
pub fn approve_again(setup: &mut Transfer) {
    let ImplementationApproval { approval, version } = implementation_approval(setup);
    let authority = &setup.published.organization.authority;
    let instructions = [approval.unapprove_version(&version), approval.approve(&authority.pubkey(), &version)];

    send(&mut setup.svm, &instructions, &[authority]).unwrap();
}

/// Unapproves the implementation version.
pub fn unapprove(setup: &mut Transfer) {
    let ImplementationApproval { approval, version } = implementation_approval(setup);
    let authority = &setup.published.organization.authority;

    send(&mut setup.svm, &[approval.unapprove_version(&version)], &[authority]).unwrap();
}

/// An interface version as a step names it: the document's text and its version account.
#[derive(Clone, Copy)]
struct NamedInterface {
    text: &'static str,
    account: Address,
}

fn named(setup: &Transfer) -> NamedInterface {
    NamedInterface { text: setup.published.interface, account: setup.published.accounts.interface_version }
}

/// Publishes `token.transfer` at `version` at the current Clock. The head stays.
fn publish_interface(setup: &mut Transfer, version: &str) -> NamedInterface {
    let organization = &setup.published.organization;
    let document = interface_document(organization, version).unwrap();
    let account = organization.publish(&mut setup.svm, INTERFACE, &document, None).unwrap();
    let text = definitions::TOKEN_TRANSFER.replace(r#""version": "1.1.0""#, &format!(r#""version": "{version}""#));

    NamedInterface { text: Box::leak(text.into_boxed_str()), account }
}

fn set_head(setup: &mut Transfer, head: &SemverV1) {
    let organization = &setup.published.organization;
    let change = IndexChange {
        authority: organization.authority.pubkey(),
        organization: organization.address,
        index: organization.index(DocumentKind::Interface, INTERFACE),
    };

    send(&mut setup.svm, &[change.set_head(head)], &[&organization.authority]).unwrap();
}

/// A transfer whose step names `interface`.
fn transfer_naming(setup: &mut Transfer, interface: NamedInterface) -> Result<(), Failure> {
    setup.published.interface = interface.text;
    setup.published.accounts.interface_version = interface.account;
    let terms = declared(setup);

    transfer(setup, &terms)
}

/// A zero minimum checks nothing.
#[test]
fn an_approval_makes_its_version_young_for_the_minimum() {
    let AgedTransfer { mut setup, moments } = aged_transfer(definitions::SYSTEM_TRANSFER);
    let terms = declared(&setup);
    transfer(&mut setup, &terms).unwrap();

    approve_again(&mut setup);
    for moment in [moments.start, moments.old_enough.just_before()] {
        moment.set(&mut setup.svm);
        let young = transfer(&mut setup, &terms).unwrap_err();
        assert!(young.is(RegistryError::VersionTooNew), "at {moment:?}: {young}");
    }

    moments.old_enough.set(&mut setup.svm);
    transfer(&mut setup, &terms).unwrap();

    approve_again(&mut setup);
    change_own_scope(&mut setup.svm, &setup.from, ScopeUpdate::SetMinimumVersionAge(NO_MINIMUM), &[]).unwrap();
    transfer(&mut setup, &terms).unwrap();
}

/// The declared principal's minimum checks the versions. Another principal of a step must not ask
/// for a longer one, even when the versions are old enough.
#[test]
fn another_principal_must_not_ask_for_a_longer_minimum() {
    let AgedTransfer { mut setup, .. } = aged_transfer(definitions::SYSTEM_TRANSFER);
    let longer = transfer(&mut setup, &BundleTerms::default()).unwrap_err();
    assert!(longer.is(RegistryError::VersionTooNew), "{longer}");

    change_own_scope(&mut setup.svm, &setup.from, ScopeUpdate::SetMinimumVersionAge(NO_MINIMUM), &[]).unwrap();
    transfer(&mut setup, &BundleTerms::default()).unwrap();
}

/// The wallet keeps the older interface version until the newer one is old enough.
#[test]
fn the_range_resolves_to_the_newest_interface_version_that_is_old_enough() {
    let AgedTransfer { mut setup, moments } = aged_transfer(definitions::SYSTEM_TRANSFER);
    let older = named(&setup);
    let newer = publish_interface(&mut setup, "1.1.1");
    set_head(&mut setup, &version(1, 1, 1));

    let early = transfer_naming(&mut setup, newer).unwrap_err();
    assert!(early.is(RegistryError::InterfaceNotResolved), "{early}");
    transfer_naming(&mut setup, older).unwrap();

    moments.old_enough.set(&mut setup.svm);
    transfer_naming(&mut setup, newer).unwrap();
    let stale = transfer_naming(&mut setup, older).unwrap_err();
    assert!(stale.is(RegistryError::InterfaceNotResolved), "{stale}");
}

/// A version that was published long ago is young from the head move that releases it.
#[test]
fn a_head_move_makes_the_versions_that_it_releases_young() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let older = named(&setup);
    let newer = publish_interface(&mut setup, "1.1.1");
    let moments = aged(&mut setup);
    set_head(&mut setup, &version(1, 1, 1));

    let early = transfer_naming(&mut setup, newer).unwrap_err();
    assert!(early.is(RegistryError::InterfaceNotResolved), "{early}");
    transfer_naming(&mut setup, older).unwrap();

    moments.old_enough.set(&mut setup.svm);
    transfer_naming(&mut setup, newer).unwrap();
}

#[test]
fn a_range_with_no_version_old_enough_refuses_the_step() {
    let AgedTransfer { mut setup, moments } = aged_transfer(definitions::SYSTEM_TRANSFER);
    let newer = publish_interface(&mut setup, "1.1.1");
    set_head(&mut setup, &version(1, 1, 1));
    setup.published.organization.remove_interface(&mut setup.svm, INTERFACE, &version(1, 1, 0)).unwrap();

    let young = transfer_naming(&mut setup, newer).unwrap_err();
    assert!(young.is(RegistryError::VersionTooNew), "{young}");

    moments.old_enough.set(&mut setup.svm);
    transfer_naming(&mut setup, newer).unwrap();
}

/// The followed scope's minimum governs, and the follower's own minimum does not count.
#[test]
fn a_follower_takes_the_minimum_of_the_scope_that_it_follows() {
    let AgedTransfer { mut setup, .. } = aged_transfer(definitions::SYSTEM_TRANSFER);
    approve_again(&mut setup);
    let leader = funded(&mut setup.svm, SOL).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &leader.pubkey()).unwrap();
    let followed = own_scope::address(&leader.pubkey());
    follow(&mut setup.svm, &setup.from.pubkey(), &followed);
    let terms = BundleTerms {
        accounts: vec![AccountMeta { address: spec_address(&followed), role: AccountRole::Readonly }],
        ..declared(&setup)
    };
    transfer(&mut setup, &terms).unwrap();

    change_own_scope(&mut setup.svm, &leader, ScopeUpdate::SetMinimumVersionAge(MINIMUM), &[]).unwrap();
    let young = transfer(&mut setup, &terms).unwrap_err();

    assert!(young.is(RegistryError::VersionTooNew), "{young}");
}

#[test]
fn check_render_refuses_a_version_younger_than_the_minimum() {
    let mut rendered = Rendered::new();
    let moments = aged(&mut rendered.setup);
    let terms = rendered.terms();
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let text = rendered.text(&[rendered.part(SOL)], &terms);
    approve_again(&mut rendered.setup);

    let young = rendered.check(&bundle, BundleForm::Steps, &text).unwrap_err();
    assert!(young.is(RegistryError::VersionTooNew), "{young}");

    moments.old_enough.set(&mut rendered.setup.svm);
    rendered.check(&bundle, BundleForm::Steps, &text).unwrap();
}

/// `execute` checks the version age under the enforced scope, and an own scope is not enforced. So
/// the text pass keeps the check under the governing scope when `execute` follows.
#[test]
fn check_render_with_its_execute_refuses_a_version_younger_than_the_minimum() {
    let mut rendered = Rendered::new();
    let moments = aged(&mut rendered.setup);
    let terms = rendered.terms();
    let bundle = rendered.setup.bundle_with(&[rendered.step(SOL)], &terms).unwrap();
    let text = rendered.text(&[rendered.part(SOL)], &terms);
    approve_again(&mut rendered.setup);

    let young = rendered.check_with_its_execute(&bundle, BundleForm::Steps, &text).unwrap_err();
    assert!(young.is(RegistryError::VersionTooNew), "{young}");

    moments.old_enough.set(&mut rendered.setup.svm);
    rendered.check_with_its_execute(&bundle, BundleForm::Steps, &text).unwrap();
}

const TEST_BUILDER_TRANSFER: &str =
    include_str!("../../../../testing/test-builder/fixtures/test-builder-transfer.json");

pub fn program_data_of(program: &Address) -> Address {
    let address = intents_registry_client::builder_program_data_address(&spec_address(program)).unwrap();

    Address::new_from_array(address.0)
}

/// Writes `slot` as the slot of the last deploy of `program`, as an upgrade in that slot does.
pub fn redeploy(svm: &mut LiteSVM, program: &Address, slot: u64) {
    let address = program_data_of(program);
    let mut account = svm.get_account(&address).unwrap();
    account.data[4..12].copy_from_slice(&slot.to_le_bytes());
    svm.set_account(address, account).unwrap();
}

/// A transfer by the test builder, whose step ends with `program_data`.
fn builder_transfer(setup: &mut Transfer, program_data: &[Address]) -> Result<(), Failure> {
    let step = setup.step("test-builder-transfer", &system_program(), SOL)?;
    let step = TestStep {
        extra_accounts: vec![spec_address(&test_builder::EXTRA_ACCOUNT)],
        program_data: program_data.iter().map(spec_address).collect(),
        ..step
    };
    let bundle = setup.bundle_with(&[step], &declared(setup))?;

    setup.send(&bundle)
}

/// Under a minimum, a step that calls a builder passes the builder's program data, and fails while
/// the builder's last deploy is younger than the minimum.
#[test]
fn a_builder_deployed_within_the_minimum_fails_the_step() {
    let AgedTransfer { mut setup, moments } = aged_transfer(TEST_BUILDER_TRANSFER);
    let program_data = program_data_of(&test_builder::ID);
    builder_transfer(&mut setup, &[program_data]).unwrap();

    let missing = builder_transfer(&mut setup, &[]).unwrap_err();
    assert!(missing.is(RegistryError::BuilderDeployment), "{missing}");
    let other = builder_transfer(&mut setup, &[program_data_of(&registry::ID)]).unwrap_err();
    assert!(other.is(RegistryError::BuilderDeployment), "{other}");

    redeploy(&mut setup.svm, &test_builder::ID, moments.start.slot);
    let young = builder_transfer(&mut setup, &[program_data]).unwrap_err();
    assert!(young.is(RegistryError::BuilderTooNew), "{young}");

    moments.old_enough.set(&mut setup.svm);
    builder_transfer(&mut setup, &[program_data]).unwrap();
}

/// The planner's plan of the transfer of `name`, with `from` as the declared principal.
fn planned(setup: &Transfer, name: &str) -> Result<intents_planner::Plan, PlanError> {
    let text = setup.intent(name, &system_program(), SOL);
    let documents = setup.published.compile(&text, &setup.fee_payer.pubkey()).unwrap();
    let from = spec_address(&setup.from.pubkey());
    let request = PlanRequest { principal: Some(from), reviewer: Some(from), ..documents.request() };

    prepare_request(&setup.svm, &request, Vec::new())
}

/// The planner refuses a version that the minimum holds back, before the registry would.
#[test]
fn the_planner_refuses_a_version_that_the_minimum_holds_back() {
    let AgedTransfer { mut setup, moments } = aged_transfer(definitions::SYSTEM_TRANSFER);
    approve_again(&mut setup);

    let young = planned(&setup, "system.token.transfer").unwrap_err();
    assert!(matches!(young, PlanError::VersionTooNew { kind: DocumentKind::Implementation, .. }), "{young}");

    moments.old_enough.set(&mut setup.svm);
    planned(&setup, "system.token.transfer").unwrap();
}

/// Under a minimum, the planner passes the builder's program data and refuses a young deploy.
#[test]
fn the_planner_passes_the_builder_program_data_under_a_minimum() {
    let AgedTransfer { mut setup, moments } = aged_transfer(TEST_BUILDER_TRANSFER);
    redeploy(&mut setup.svm, &test_builder::ID, moments.start.slot);

    let young = planned(&setup, "test-builder-transfer").unwrap_err();
    assert!(matches!(young, PlanError::BuilderTooNew { .. }), "{young}");

    moments.old_enough.set(&mut setup.svm);
    let plan = planned(&setup, "test-builder-transfer").unwrap();
    let program_data = spec_address(&program_data_of(&test_builder::ID));
    let named = plan.transaction.instructions.iter().flat_map(|instruction| &instruction.accounts);
    assert!(named.into_iter().any(|meta| meta.address == program_data));
}

/// The units of `execute` for the plan of one step.
fn units(setup: &mut Transfer, step: TestStep, terms: &BundleTerms) -> u64 {
    let bundle = setup.bundle_with(&[step], terms).unwrap();
    let sent = send_plan(&mut setup.svm, &bundle, &[&setup.fee_payer, &setup.from]).unwrap();

    units_consumed(&sent.logs, &registry::ID).unwrap()
}

/// The cost of a minimum version age for a static step and for a builder step. Each pair runs with
/// the same keys, so only the minimum differs.
#[test]
fn measure_a_step_under_a_minimum_version_age() {
    for (implementation, name) in
        [(definitions::SYSTEM_TRANSFER, "system.token.transfer"), (TEST_BUILDER_TRANSFER, "test-builder-transfer")]
    {
        let mut setup = Transfer::new(implementation).unwrap();
        own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
        own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
        crate::execute::enforce(&mut setup.svm, &setup.from).unwrap();
        let terms = declared(&setup);
        let step = |setup: &Transfer, program_data: Vec<intents_spec::Address>| {
            let step = setup.step(name, &system_program(), SOL).unwrap();
            let extra = if name == "test-builder-transfer" {
                vec![spec_address(&test_builder::EXTRA_ACCOUNT)]
            } else {
                Vec::new()
            };
            TestStep { extra_accounts: extra, program_data, ..step }
        };
        let plain = step(&setup, Vec::new());
        let without = units(&mut setup, plain, &terms);

        Moment::now(&setup.svm).later(1_000, 10_000).set(&mut setup.svm);
        change_own_scope(&mut setup.svm, &setup.from, ScopeUpdate::SetMinimumVersionAge(MINIMUM), &[]).unwrap();
        let program_data = match name == "test-builder-transfer" {
            true => vec![spec_address(&program_data_of(&test_builder::ID))],
            false => Vec::new(),
        };
        let aged = step(&setup, program_data);
        let with = units(&mut setup, aged, &terms);

        println!("MEASURE minimum version age, {name}: {} CU more, {without} CU without it", with - without);
    }
}
