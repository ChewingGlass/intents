//! The hooks of the principal's guards around the steps of `execute`, with the scope-guard program.
//! The principal is `from`, in an enforced own scope that admits `chewing.glass` and names the guard.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the fixtures panic like the tests that call them"
)]

use anchor_lang::solana_program::instruction::{AccountMeta as SolanaMeta, Instruction as SolanaInstruction};
use anchor_lang::Address;
use anchor_v2_testing::Signer;
use bytemuck::Zeroable;
use intents_planner::AccountMeta;
use intents_program_testing::definitions;
use intents_spec::registry::guard_hook::EXECUTOR_SEED;
use intents_spec::wire::PodU32;
use intents_spec::{AccountRole, Interface};
use registry::RegistryError;
use scope_guard::state::{config_address, counter_address, ConfigV1, CounterV1, MintRule, TimingRule, VERSION};
use scope_guard::GuardError;

use crate::client::system_program;
use crate::execute::{enforce, BundleTerms, TestGuard, Transfer};
use crate::intents::spec_address;
use crate::svm::{failure, lamports, send, SOL};
use crate::vector::guard::cap;
use crate::vector::own_scope;

const SCOPE_GUARD: &[u8] = include_bytes!("../../../../target/deploy/scope_guard.so");
const RELAY_FEE: u64 = 5_000;
const AMOUNT: u64 = SOL;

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
        own_scope::set_defaults(&mut setup.svm, &["org:chewing.glass"]).unwrap();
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

        TimingRule {
            interface: scope_guard::interface_key(interface.id()),
            delay: PodU32::new(delay),
            cooldown: PodU32::new(0),
        }
    }

    /// Configures the guard as the scope's authority, registers `from`'s counter, then adds the
    /// guard to the scope.
    fn install(&mut self, rules: &[MintRule], timings: &[TimingRule]) {
        let from = self.setup.from.pubkey();
        let mut config = ConfigV1 { version: VERSION, scope: spec_address(&self.scope), ..ConfigV1::zeroed() };
        config.mint_count = u8::try_from(rules.len()).unwrap();
        config.mints.iter_mut().zip(rules).for_each(|(slot, rule)| *slot = *rule);
        config.timing_count = u8::try_from(timings.len()).unwrap();
        config.timings.iter_mut().zip(timings).for_each(|(slot, rule)| *slot = *rule);
        let configure = SolanaInstruction {
            program_id: scope_guard::ID,
            accounts: vec![
                SolanaMeta::new(from, true),
                SolanaMeta::new_readonly(self.scope, false),
                SolanaMeta::new(self.config, false),
                SolanaMeta::new_readonly(system_program(), false),
            ],
            data: anchor_lang::InstructionData::data(&scope_guard::instruction::Configure {
                config: bytemuck::cast(config),
            }),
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

    fn counter(&self) -> CounterV1 {
        let account = self.setup.svm.get_account(&self.counter).unwrap();

        *bytemuck::from_bytes(&account.data[8..8 + core::mem::size_of::<CounterV1>()])
    }

    fn transfer(&mut self, amount: u64, terms: &BundleTerms) -> Result<(), crate::svm::Failure> {
        let slot = self.setup.svm.get_sysvar::<solana_clock::Clock>().slot;
        self.setup.svm.warp_to_slot(slot.saturating_add(1));
        let step = self.setup.step("system.token.transfer", &system_program(), amount)?;
        let bundle = self.setup.bundle_with(&[step], terms)?;

        self.setup.send(&bundle)
    }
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
    assert_eq!((counter.phase(), counter.step_count, counter.slot.get()), (Ok(scope_guard::CallPhase::Idle), 1, slot));
    assert_eq!(lamports(&guarded.setup.svm, &guarded.setup.to.pubkey()), AMOUNT);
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
