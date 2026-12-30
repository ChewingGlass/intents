//! The hooks of the principal's guards around the steps of `execute`, with the scope-guard program.
//! The principal is `from`, in an enforced own scope that admits `solana.org` and names the guard.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the fixtures panic like the tests that call them"
)]

use anchor_lang::solana_program::instruction::{AccountMeta as SolanaMeta, Instruction as SolanaInstruction};
use anchor_lang::Address;
use anchor_v2_testing::Signer;
use intents_planner::AccountMeta;
use intents_program_testing::{definitions, Documents};
use intents_spec::registry::guard::schedule::ScheduleHeadV1;
use intents_spec::registry::guard::{GuardCounter, GuardCounterDoc};
use intents_spec::registry::guard_hook::{BeforeClaim, GuardStepV3, EXECUTOR_SEED, GUARD_BEFORE_V3};
use intents_spec::wire::PodU32;
use intents_spec::{AccountRole, Implementation, Interface};
use registry::RegistryError;
use scope_guard::instructions::ConfigureArgs;
use scope_guard::state::{config_address, counter_address, MintRule, TimingRule};
use scope_guard::GuardError;

use crate::client::system_program;
use crate::execute::{enforce, BundleTerms, TestGuard, TestStep, Transfer};
use crate::fixture::DocumentTarget;
use crate::intents::{catalog, report, spec_address};
use crate::svm::{failure, lamports, send, SOL};
use crate::vector::guard::cap;
use crate::vector::own_scope;

const SCOPE_GUARD: &[u8] = include_bytes!("../../../../target/deploy/scope_guard.so");
const RELAY_FEE: u64 = 5_000;
const AMOUNT: u64 = SOL;
const DELAY_SECONDS: u32 = 60;

pub struct Guarded {
    pub setup: Transfer,
    pub scope: Address,
    config: Address,
    pub counter: Address,
    executor: Address,
}

impl Guarded {
    /// `from`'s own scope, enforced, with the scope guard under `rules`.
    fn new(rules: &[MintRule]) -> Self {
        Self::with_delay(rules, None)
    }

    /// `new`, where the guard delays the transfer's interface by `delay` seconds.
    pub fn with_delay(rules: &[MintRule], delay: Option<u32>) -> Self {
        let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
        setup.svm.add_program(scope_guard::ID, SCOPE_GUARD).unwrap();
        own_scope::set_defaults(&mut setup.svm, &["org:solana.org"]).unwrap();
        own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
        enforce(&mut setup.svm, &setup.from).unwrap();

        let from = setup.from.pubkey();
        let scope = own_scope::address(&from);
        let mut guarded = Self {
            config: config_address(&scope),
            counter: counter_address(&scope, &from),
            executor: Address::find_program_address(&[EXECUTOR_SEED, scope_guard::ID.as_ref()], &registry::ID).0,
            scope,
            setup,
        };
        let timings: Vec<_> = delay.map(|delay| guarded.transfer_delay(delay)).into_iter().collect();
        guarded.install(rules, &timings);

        guarded
    }

    fn transfer_delay(&self, delay: u32) -> TimingRule {
        let step = self.setup.step("system.token.transfer", &system_program(), AMOUNT).unwrap();
        let interface = Interface::parse(&step.documents.interface).unwrap();

        TimingRule { delay: PodU32::new(delay), ..TimingRule::none(scope_guard::interface_key(interface.id())) }
    }

    /// Configures the guard as the scope's authority, registers `from`'s counter, then adds the
    /// guard to the scope.
    fn install(&mut self, rules: &[MintRule], timings: &[TimingRule]) {
        let from = self.setup.from.pubkey();
        let args = ConfigureArgs::of(scope_guard::Unlisted::Refuse, rules, timings);
        let configure = SolanaInstruction {
            program_id: scope_guard::ID,
            accounts: vec![
                SolanaMeta::new(from, true),
                SolanaMeta::new_readonly(self.scope, false),
                SolanaMeta::new(self.config, false),
                SolanaMeta::new_readonly(system_program(), false),
            ],
            data: anchor_lang::InstructionData::data(&scope_guard::instruction::Configure { args }),
        };
        let register = SolanaInstruction {
            program_id: scope_guard::ID,
            accounts: vec![
                SolanaMeta::new(from, true),
                SolanaMeta::new_readonly(self.scope, false),
                SolanaMeta::new_readonly(self.config, false),
                SolanaMeta::new_readonly(from, false),
                SolanaMeta::new(self.counter, false),
                SolanaMeta::new_readonly(system_program(), false),
            ],
            data: anchor_lang::InstructionData::data(&scope_guard::instruction::Register {}),
        };
        let guard = registry::ScopeGuardArgs { program: scope_guard::ID, config: self.config };
        let add_guard = SolanaInstruction {
            program_id: registry::ID,
            accounts: vec![
                SolanaMeta::new(self.scope, false),
                SolanaMeta::new(from, true),
                SolanaMeta::new_readonly(system_program(), false),
                SolanaMeta::new(own_scope::pending(&self.scope), false),
            ],
            data: anchor_lang::InstructionData::data(&registry::instruction::UpdateScope {
                update: registry::ScopeUpdate::AddGuard(guard),
            }),
        };

        send(&mut self.setup.svm, &[configure, register, add_guard], &[&self.setup.from]).unwrap();
    }

    pub fn terms(&self, relay_fee: Option<u64>) -> BundleTerms {
        let readonly = |address: &Address| AccountMeta { address: spec_address(address), role: AccountRole::Readonly };

        BundleTerms {
            principal: Some(self.setup.from.pubkey()),
            relay_fee,
            guards: vec![TestGuard { counter: self.counter, tail: Vec::new() }],
            accounts: [self.executor, scope_guard::ID, self.config].iter().map(readonly).collect(),
            ..BundleTerms::default()
        }
    }

    /// The fixed part of the counter, after its Anchor header and the tail's length.
    fn counter(&self) -> GuardCounterDoc {
        let account = self.setup.svm.get_account(&self.counter).unwrap();
        let start = intents_builder::stored::tail_offset::<scope_guard::state::CounterV2>();

        *GuardCounter::parse(&account.data[start..]).unwrap().fixed_part()
    }

    fn transfer(&mut self, amount: u64, terms: &BundleTerms) -> Result<(), crate::svm::Failure> {
        let slot = self.setup.svm.get_sysvar::<solana_clock::Clock>().slot;
        self.setup.svm.warp_to_slot(slot.saturating_add(1));
        let step = self.setup.step("system.token.transfer", &system_program(), amount)?;
        let bundle = self.setup.bundle_with(&[step], terms)?;

        self.setup.send(&bundle)
    }

    /// Writes the schedule of the stated action `action` into the counter, then waits `seconds`.
    /// Only a step of `guard.schedule` writes one onchain, and this key signs no text.
    pub fn schedule(&mut self, action: Vec<u8>, seconds: u32) {
        let setup = &mut self.setup;
        let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
        let head = ScheduleHeadV1::new(u64::try_from(clock.unix_timestamp).unwrap(), &action).unwrap();
        let mut account = setup.svm.get_account(&self.counter).unwrap();
        account.data.extend_from_slice(bytemuck::bytes_of(&head));
        account.data.extend_from_slice(&action);
        let start = intents_builder::stored::tail_offset::<scope_guard::state::CounterV2>();
        let tail_len = u32::try_from(account.data.len() - start).unwrap().to_le_bytes();
        account.data[start - 4..start].copy_from_slice(&tail_len);
        account.lamports = setup.svm.minimum_balance_for_rent_exemption(account.data.len());
        setup.svm.set_account(self.counter, account).unwrap();

        clock.unix_timestamp = clock.unix_timestamp.saturating_add(i64::from(seconds));
        setup.svm.set_sysvar(&clock);
    }

    /// `step` under the next version of `system.token.transfer`, which the organization publishes
    /// and approves. The intent bytes stay the same.
    fn under_next_implementation(&mut self, mut step: TestStep) -> TestStep {
        let text = definitions::SYSTEM_TRANSFER.replace(r#""version": "1.0.3""#, r#""version": "1.0.4""#);
        let setup = &mut self.setup;
        let organization = &setup.published.organization;
        let mut catalog = catalog(organization);
        catalog.compile_interface(setup.published.interface).map_err(report).unwrap();
        let document = catalog.compile_implementation(&text).map_err(report).unwrap().bytes.clone();
        let [interface_index, implementation_index, interface_version, _] = step.fixed;
        let version =
            organization.publish(&mut setup.svm, "system.token.transfer", &document, Some(interface_index)).unwrap();
        let approval = organization.approval(&interface_index, &implementation_index);
        organization.approve(&mut setup.svm, &approval, &DocumentTarget::of(&document).unwrap().version).unwrap();

        step.fixed = [interface_index, implementation_index, interface_version, version];
        step.documents.implementation = document;

        step
    }
}

/// The stated value that schedules `intent` of `documents`: the version accounts of its documents,
/// then the intent. The guard records its SHA-256, which `execute` claims for an unchained step.
pub fn stated_action(intent: &[u8], documents: &Documents) -> Vec<u8> {
    let interface = Interface::parse(&documents.interface).unwrap();
    let implementation = Implementation::parse(&documents.implementation).unwrap();
    let version = |kind, id| intents_engine::version_address(kind, id).unwrap();
    let versions = intents_spec::IntentVersions {
        interface: version(intents_spec::wire::DocumentKind::Interface, interface.id()),
        implementation: version(intents_spec::wire::DocumentKind::Implementation, implementation.id()),
    };

    intents_spec::Versioned { versions, bytes: intent }.to_vec()
}

pub fn refused_by(failed: &crate::svm::Failure, error: GuardError) -> bool {
    matches!(anchor_lang::prelude::ProgramError::from(error), anchor_lang::prelude::ProgramError::Custom(code) if failed.custom_code() == Some(code))
}

#[test]
fn execute_runs_each_guard_before_and_after_the_steps() {
    let mut guarded = Guarded::new(&[cap(Address::default(), 100 * SOL)]);
    let terms = guarded.terms(None);

    guarded.transfer(AMOUNT, &terms).unwrap();

    let counter = guarded.counter();
    let slot = guarded.setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    assert_eq!(
        (counter.phase.get(), counter.step_count, counter.slot.get()),
        (Ok(scope_guard::CallPhase::Idle), 1, slot)
    );
    assert_eq!(lamports(&guarded.setup.svm, &guarded.setup.to.pubkey()), AMOUNT);
}

/// `execute` takes the fee payer, the rent payer and System before its remaining accounts.
const EXECUTE_FIXED_ACCOUNTS: usize = 3;

/// The before hook carries the claim that `execute` reads from the bundle: the principal, the
/// governing scope and the relay fee, each step's version accounts and ids, the step args that the
/// bundle hash covers, and the hash of each writable remaining account but the principal and the
/// counter.
#[test]
fn the_before_hook_claims_the_bundle_that_execute_runs() {
    let mut guarded = Guarded::new(&[cap(Address::default(), 100 * SOL)]);
    let terms = guarded.terms(Some(RELAY_FEE));
    let step = guarded.setup.step("system.token.transfer", &system_program(), AMOUNT).unwrap();
    let [_, _, interface_version, implementation_version] = step.fixed;
    let interface = *Interface::parse(&step.documents.interface).unwrap().id();
    let implementation = *Implementation::parse(&step.documents.implementation).unwrap().id();
    let bundle = guarded.setup.bundle_with(&[step], &terms).unwrap();
    let signers = [&guarded.setup.fee_payer, &guarded.setup.from];
    let sent = crate::svm::send_plan(&mut guarded.setup.svm, &bundle, &signers).unwrap();

    let hooks: Vec<Vec<u8>> =
        sent.inner_instructions.iter().flatten().map(|inner| inner.instruction.data.clone()).collect();
    let before = hooks.iter().find(|data| data.starts_with(&GUARD_BEFORE_V3)).unwrap();
    let claim = BeforeClaim::parse(before).unwrap();
    let head = claim.head();
    assert_eq!((head.step_count, head.tail_count, head.relay_fee.get()), (1, 0, RELAY_FEE),);
    assert_eq!([head.principal, head.scope], [&guarded.setup.from.pubkey(), &guarded.scope].map(spec_address));

    let execute =
        bundle.transaction.instructions.iter().find(|call| call.data.starts_with(&intents_spec::EXECUTE)).unwrap();
    let excluded = [&guarded.setup.from.pubkey(), &guarded.counter].map(spec_address);
    let mut tracked: Vec<intents_spec::Address> = Vec::new();
    for meta in execute.accounts.iter().skip(EXECUTE_FIXED_ACCOUNTS) {
        if meta.role.writable() && !excluded.contains(&meta.address) && !tracked.contains(&meta.address) {
            tracked.push(meta.address);
        }
    }

    let addresses: Vec<u8> = tracked.iter().flat_map(|address| address.0).collect();
    assert!(tracked.contains(&spec_address(&guarded.setup.to.pubkey())));
    assert_eq!(usize::from(head.tracked_count), tracked.len());
    assert_eq!(head.tracked_hash, anchor_lang::solana_program::hash::hash(&addresses).to_bytes());

    let [step] = claim.steps().collect::<Vec<_>>().try_into().unwrap();
    let versions = intents_spec::IntentVersions {
        interface: spec_address(&interface_version),
        implementation: spec_address(&implementation_version),
    };
    assert_eq!(*step.documents, GuardStepV3 { versions, interface, implementation });
    let args_len = u16::try_from(step.args.len()).unwrap().to_le_bytes();
    let step_args = [&args_len[..], step.args].concat();
    assert_eq!(head.bundle_hash, anchor_lang::solana_program::hash::hash(&step_args).to_bytes());
    assert!(execute.data.windows(step.args.len()).any(|window| window == step.args));
}

/// The cap is the transfer and the relay fee. The after hook counts the fee once, so the bundle
/// passes, and the next transfer finds the cap spent.
#[test]
fn the_breaker_counts_a_bundle_and_its_relay_fee_once() {
    let mut guarded = Guarded::new(&[cap(Address::default(), AMOUNT + RELAY_FEE)]);
    let relayed = guarded.terms(Some(RELAY_FEE));
    guarded.transfer(AMOUNT, &relayed).unwrap();

    let unrelayed = guarded.terms(None);
    let failed = guarded.transfer(1, &unrelayed).unwrap_err();

    assert!(refused_by(&failed, GuardError::SpendLimit), "{failed}");
}

#[test]
fn a_guard_that_refuses_fails_the_bundle() {
    let mut guarded = Guarded::new(&[cap(Address::default(), AMOUNT - 1)]);
    let terms = guarded.terms(None);

    let failed = guarded.transfer(AMOUNT, &terms).unwrap_err();

    assert!(refused_by(&failed, GuardError::SpendLimit), "{failed}");
    assert_eq!(lamports(&guarded.setup.svm, &guarded.setup.to.pubkey()), 0);
}

/// Only the declared principal's guards run, so a step principal with a guarded scope fails when
/// the bundle declares no principal.
#[test]
fn an_undeclared_principal_with_a_guarded_scope_fails() {
    let mut guarded = Guarded::new(&[cap(Address::default(), 100 * SOL)]);
    let undeclared = BundleTerms::default();

    let failed = guarded.transfer(AMOUNT, &undeclared).unwrap_err();

    assert!(failed.is(RegistryError::ScopeGuardUnavailable), "{failed}");
}

#[test]
fn a_counter_that_the_guard_does_not_own_fails() {
    let mut guarded = Guarded::new(&[cap(Address::default(), 100 * SOL)]);
    let mut terms = guarded.terms(None);
    terms.guards = vec![TestGuard { counter: guarded.setup.to.pubkey(), tail: Vec::new() }];

    let failed = guarded.transfer(AMOUNT, &terms).unwrap_err();

    assert!(failed.is(RegistryError::WrongGuardAccounts), "{failed}");
}

#[test]
fn a_missing_executor_or_guard_entry_fails() {
    let mut guarded = Guarded::new(&[cap(Address::default(), 100 * SOL)]);
    let mut no_executor = guarded.terms(None);
    no_executor.accounts.remove(0);
    let failed = guarded.transfer(AMOUNT, &no_executor).unwrap_err();
    assert!(failed.is(RegistryError::WrongGuardAccounts), "{failed}");

    let mut no_entry = guarded.terms(None);
    no_entry.guards.clear();
    let failed = guarded.transfer(AMOUNT, &no_entry).unwrap_err();

    assert!(failed.is(RegistryError::WrongGuardAccounts), "{failed}");
}

/// The transfer's recipient is the executor PDA, so the built instruction names it.
#[test]
fn a_built_instruction_that_names_an_executor_fails() {
    let mut guarded = Guarded::new(&[cap(Address::default(), 100 * SOL)]);
    guarded.setup.to = anchor_v2_testing::Keypair::new();
    let executor = guarded.executor;
    let text = guarded.setup.intent("system.token.transfer", &system_program(), AMOUNT);
    let text = text.replace(&guarded.setup.to.pubkey().to_string(), &executor.to_string());
    let planned = guarded.setup.published.compile(&text, &guarded.setup.fee_payer.pubkey()).unwrap().built_only();
    let plan =
        intents_program_testing::prepare(&guarded.setup.svm, &planned).map_err(|error| failure(error.to_string()));
    let step = guarded.setup.supplied_step(&text, plan.unwrap().transaction.instructions, false).unwrap();
    let bundle = guarded.setup.bundle_with(&[step], &guarded.terms(None)).unwrap();

    let failed = guarded.setup.send(&bundle).unwrap_err();

    assert!(failed.is(RegistryError::ReservedAccountInSpan), "{failed}");
}

/// A delay covers the implementation, so a schedule of one implementation does not run the same
/// intent bytes under another approved version.
#[test]
fn a_schedule_does_not_run_under_another_implementation() {
    let mut guarded = Guarded::with_delay(&[cap(Address::default(), 100 * SOL)], Some(DELAY_SECONDS));
    let terms = guarded.terms(None);
    let scheduled = guarded.setup.step("system.token.transfer", &system_program(), AMOUNT).unwrap();
    let next = guarded.setup.step("system.token.transfer", &system_program(), AMOUNT).unwrap();
    let other = guarded.under_next_implementation(next);
    assert_eq!(other.documents.intent, scheduled.documents.intent);

    guarded.schedule(stated_action(&scheduled.documents.intent, &scheduled.documents), DELAY_SECONDS);
    let bundle = guarded.setup.bundle_with(&[other], &terms).unwrap();
    let failed = guarded.setup.send(&bundle).unwrap_err();
    assert!(refused_by(&failed, GuardError::Delay), "{failed}");

    let bundle = guarded.setup.bundle_with(&[scheduled], &terms).unwrap();
    guarded.setup.send(&bundle).unwrap();
    assert_eq!(lamports(&guarded.setup.svm, &guarded.setup.to.pubkey()), AMOUNT);
}
