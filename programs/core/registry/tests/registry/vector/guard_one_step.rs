//! Each guard rule action is one step: it sets its rule, creates the config and the signer's counter
//! where they are missing, and adds the scope guard to the scope where the scope does not name it.
//! The wallet's next text then runs through the guard's hooks.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the helpers panic like the tests that call them"
)]

use anchor_lang::{Discriminator, InstructionData};
use intents_planner::Plan;
use intents_spec::invocation::execute_args::StepView;
use intents_spec::registry::guard::GuardConfig;
use intents_spec::registry::scope::{
    Enforcement, GuardTarget, Scope, ScopeGuardsV3, ScopeHeader, ScopeLock, MAX_GUARDS, SCOPE_SEED,
};
use intents_spec::wire::{DocumentKind, PodU16};
use registry::{CreateScopeArgs, RegistryError};
use scope_guard::state::{config_address, counter_address};
use scope_guard::GuardError;

use crate::fixture::DocumentTarget;
use crate::intents::{catalog, intent_text, report as compile_error};

use super::scope::{entry, install};
use super::*;
use crate::cost::Cost;

const GUARD_SO: &[u8] = include_bytes!("../../../../../target/deploy/scope_guard.so");
const SOL_MINT: &str = "11111111111111111111111111111111";
const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const MAX_TEXT_LEN: usize = 1_024;
const TENTH_SOL: u64 = 100_000_000;
const BINDS: &str = "the guard then binds each wallet that the scope governs";

/// The interface and the implementation of the guard action `name`.
fn guard_documents(name: &str) -> Option<(&'static str, &'static str)> {
    macro_rules! documents {
        ($name:literal) => {
            (
                include_str!(concat!(
                    "../../../../../../definitions/solana.org/compiled/interfaces/guard/",
                    $name,
                    ".json"
                )),
                include_str!(concat!(
                    "../../../../../../definitions/solana.org/compiled/implementations/intents/guard/",
                    $name,
                    ".json"
                )),
            )
        };
    }

    match name {
        "limitOutflow" => Some(documents!("limitOutflow")),
        "blockUnlistedTokens" => Some(documents!("blockUnlistedTokens")),
        "allowUnlistedTokens" => Some(documents!("allowUnlistedTokens")),
        "delayAction" => Some(documents!("delayAction")),
        "schedule" => Some(documents!("schedule")),
        "cancelSchedule" => Some(documents!("cancelSchedule")),
        "cancelByVersion" => Some(documents!("cancelByVersion")),
        _ => None,
    }
}

/// A wallet that sends SOL with `system.token.transfer` and signs the guard actions.
struct OneStep {
    setup: Setup,
    published: Vec<&'static str>,
    /// Test documents that each plan's catalog holds: an interface and its implementation.
    extra: Vec<(&'static str, &'static str)>,
    /// The compute units of the last text that `run` sent.
    units: u64,
    /// The rent payer of each plan, which is the wallet unless a test names another.
    rent_payer: Option<Address>,
}

impl OneStep {
    fn new() -> Self {
        Self::with_setup(Setup::for_definition(definitions::TOKEN_TRANSFER, definitions::SYSTEM_TRANSFER).unwrap())
    }

    /// A wallet whose own scope starts with `rules` only.
    fn with_rules(rules: &[&str]) -> Self {
        let setup = Setup::with_default_rules(definitions::TOKEN_TRANSFER, definitions::SYSTEM_TRANSFER, rules);

        Self::with_setup(setup.unwrap())
    }

    fn with_setup(mut setup: Setup) -> Self {
        setup.svm.add_program(scope_guard::ID, GUARD_SO).unwrap();
        setup.svm.airdrop(&setup.wallet.system_address(), 5 * SOL).unwrap();

        Self { setup, published: Vec::new(), extra: Vec::new(), units: 0, rent_payer: None }
    }

    fn vault(&self) -> Address {
        self.setup.wallet.system_address()
    }

    /// The wallet's own scope, which no change has bound yet.
    fn own_scope(&self) -> Address {
        own_scope::address(&self.vault())
    }

    /// Signs and sends `guard.<action>` with `inputs`, and returns the signed text.
    fn run(&mut self, action: &'static str, inputs: &str) -> Result<String, Failure> {
        let plan = self.plan(action, inputs)?;

        self.sign_and_send(&plan)
    }

    /// The plan of `guard.<action>` with `inputs`, once its documents are published.
    fn plan(&mut self, action: &'static str, inputs: &str) -> Result<Plan, Failure> {
        let documents = guard_documents(action).ok_or_else(|| failure(format!("no guard action {action}")))?;
        let name = format!("guard.{action}");

        self.plan_of(action, &name, &format!("intents.{name}"), documents, inputs)
    }

    /// The plan of the interface `name` under `implementation`, which `documents` define.
    fn plan_of(
        &mut self,
        key: &'static str,
        name: &str,
        implementation: &str,
        documents: (&'static str, &'static str),
        inputs: &str,
    ) -> Result<Plan, Failure> {
        let mut compiled = catalog(&self.setup.published.organization);
        compiled.compile_interface(definitions::TOKEN_TRANSFER).map_err(compile_error)?;
        compiled.compile_implementation(definitions::SYSTEM_TRANSFER).map_err(compile_error)?;
        for (interface, implementation) in &self.extra {
            compiled.compile_interface(interface).map_err(compile_error)?;
            compiled.compile_implementation(implementation).map_err(compile_error)?;
        }

        let interface_doc = compiled.compile_interface(documents.0).map_err(compile_error)?.bytes.clone();
        let implementation_doc = compiled.compile_implementation(documents.1).map_err(compile_error)?.bytes.clone();
        if !self.published.contains(&key) {
            self.publish_as(name, implementation, &interface_doc, &implementation_doc)?;
            self.published.push(key);
        }

        let request = intent_text(name, implementation, inputs);
        let compiled = compiled.compile_intent(&request).map_err(compile_error)?;
        let documents = Documents::from_compiled(compiled, &self.setup.payer.pubkey());
        let terms = PlanTerms { relay_fee: None, issued_at: NOW };
        let rent_payer = self.rent_payer.unwrap_or_else(|| self.vault());

        self.setup.planned_with_rent_payer(&[&documents], terms, &rent_payer)
    }

    /// Signs the text that `plan` renders and sends it, and returns the text.
    fn sign_and_send(&mut self, plan: &Plan) -> Result<String, Failure> {
        let slot = self.setup.svm.get_sysvar::<solana_clock::Clock>().slot;
        self.setup.svm.warp_to_slot(slot + 1);
        let statement = self.setup.prepare(plan, None)?;
        let text = statement.text.clone();
        let signature = self.setup.owner.sign_message(text.as_bytes());
        let transaction = statement.instructions(signature.as_ref(), None)?;
        self.units = send(&mut self.setup.svm, &transaction, &[&self.setup.payer])?.compute_units_consumed;

        Ok(text)
    }

    /// What `guard.<action>` with `inputs` costs, without sending it.
    fn cost_of(&mut self, action: &'static str, inputs: &str) -> Result<Cost, Failure> {
        let plan = self.plan(action, inputs)?;
        let slot = self.setup.svm.get_sysvar::<solana_clock::Clock>().slot;
        self.setup.svm.warp_to_slot(slot + 1);

        self.setup.cost_of(&plan)
    }

    /// Publishes the test documents `documents` as `name` and `implementation`, so the catalog of each
    /// later plan holds them too.
    fn publish_extra(
        &mut self,
        name: &str,
        implementation: &str,
        documents: (&'static str, &'static str),
    ) -> Result<(), Failure> {
        let mut compiled = catalog(&self.setup.published.organization);
        let interface_doc = compiled.compile_interface(documents.0).map_err(compile_error)?.bytes.clone();
        let implementation_doc = compiled.compile_implementation(documents.1).map_err(compile_error)?.bytes.clone();
        self.extra.push(documents);

        self.publish_as(name, implementation, &interface_doc, &implementation_doc)
    }

    fn publish_as(&mut self, name: &str, named: &str, interface: &[u8], implementation: &[u8]) -> Result<(), Failure> {
        let interface_published = self.exists(&self.setup.published.organization.index(DocumentKind::Interface, name));
        let setup = &mut self.setup;
        let organization = &setup.published.organization;
        let interface_index = organization.index(DocumentKind::Interface, name);
        let implementation_index = organization.index(DocumentKind::Implementation, named);
        if !interface_published {
            organization.publish_head(&mut setup.svm, name, interface)?;
        }

        organization.publish(&mut setup.svm, named, implementation, Some(interface_index))?;
        let version = DocumentTarget::of(implementation)?.version;

        organization.approve(&mut setup.svm, &organization.approval(&interface_index, &implementation_index), &version)
    }

    /// A cap of `lamports` on SOL in `scope`, over 60 seconds.
    fn cap_sol(&mut self, scope: &Address, lamports: u64) -> Result<String, Failure> {
        self.cap(scope, SOL_MINT, lamports)
    }

    fn cap(&mut self, scope: &Address, mint: &str, amount: u64) -> Result<String, Failure> {
        let vault = self.vault();
        let inputs = format!(
            r#"{{"authority":"{vault}","scope":"{scope}","mint":"{mint}","amount":"{amount}","windowSeconds":"60"}}"#
        );

        self.run("limitOutflow", &inputs)
    }

    /// A SOL cap of `lamports` that creates the counter of `wallet`.
    fn cap_sol_for(&mut self, scope: &Address, lamports: u64, wallet: &Address) -> Result<String, Failure> {
        let vault = self.vault();
        let inputs = format!(
            r#"{{"authority":"{vault}","scope":"{scope}","wallet":"{wallet}","mint":"{SOL_MINT}","amount":"{lamports}","windowSeconds":"60"}}"#
        );

        self.run("limitOutflow", &inputs)
    }

    /// Makes the wallet of `owner` the setup's wallet again, as `install` left it.
    fn use_wallet(&mut self, owner: Keypair, scope: Option<Address>) {
        let identity = identity(owner.pubkey().as_ref(), VectorScope::Own, 0);
        self.setup.wallet = VectorSigner::new(self.setup.verifier, &identity, |_| Ok(Vec::new()));
        self.setup.owner = owner;
        self.setup.scope = scope;
    }

    /// Sends `scope_ensure_guard` of the scope guard for `scope` as `authority`, with `config`.
    fn ensure(
        &mut self,
        scope: &Address,
        authority: &Keypair,
        program: Address,
        config: Address,
    ) -> Result<u64, Failure> {
        let instruction = Instruction {
            program_id: registry::ID,
            accounts: vec![
                AccountMeta::new(*scope, false),
                AccountMeta::new_readonly(authority.pubkey(), true),
                AccountMeta::new_readonly(config, false),
            ],
            data: registry::instruction::ScopeEnsureGuard { guard: registry::ScopeGuardArgs { program, config } }
                .data(),
        };
        let payer = self.setup.payer.insecure_clone();

        send(&mut self.setup.svm, &[instruction], &[&payer, authority]).map(|sent| sent.compute_units_consumed)
    }

    /// An account at `address` that `owner` owns and that holds data.
    fn plant(&mut self, address: Address, owner: Address) {
        let account =
            solana_account::Account { lamports: SOL, data: vec![1; 64], owner, executable: false, rent_epoch: 0 };
        self.setup.svm.set_account(address, account).unwrap();
    }

    /// The stated value of a send of `lamports`: its version accounts, then its intent.
    fn stated_send(&self, lamports: u64) -> Vec<u8> {
        let text = self.setup.intent("system.token.transfer", self.vault(), Address::default(), lamports);
        let documents = self.setup.published.compile(&text, &self.setup.payer.pubkey()).unwrap();
        let version = |kind, id: &intents_spec::wire::DocumentIdV1| intents_engine::version_address(kind, id).unwrap();
        let interface = intents_spec::Interface::parse(&documents.interface).unwrap();
        let implementation = intents_spec::Implementation::parse(&documents.implementation).unwrap();
        let versions = intents_spec::IntentVersions {
            interface: version(DocumentKind::Interface, interface.id()),
            implementation: version(DocumentKind::Implementation, implementation.id()),
        };

        intents_spec::Versioned { versions, bytes: &documents.intent }.to_vec()
    }

    fn wait(&mut self, seconds: i64) {
        let mut clock = self.setup.svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp += seconds;
        self.setup.svm.set_sysvar(&clock);
    }

    fn send_sol(&mut self, lamports: u64) -> Result<TransactionMetadata, Failure> {
        let plan = self.setup.plan("system.token.transfer", self.vault(), Address::default(), lamports)?;
        let transaction = self.setup.signed(&plan, None)?;

        send(&mut self.setup.svm, &transaction, &[&self.setup.payer])
    }

    fn header(&self, scope: &Address) -> ScopeHeader {
        let data = self.setup.svm.get_account(scope).unwrap().data;

        *Scope::parse(&data).unwrap().header
    }

    fn edit_header(&mut self, scope: &Address, edit: impl FnOnce(&mut ScopeHeader)) {
        let mut account = self.setup.svm.get_account(scope).unwrap();
        edit(intents_spec::account_fixed_mut(&mut account.data).unwrap());
        self.setup.svm.set_account(*scope, account).unwrap();
    }

    /// Removes the entry `rule` from `scope`, and returns the scope account as it was.
    fn remove_scope_entry(&mut self, scope: &Address, rule: &str) -> solana_account::Account {
        let account = self.setup.svm.get_account(scope).unwrap();
        let parsed = Scope::parse(&account.data).unwrap();
        let kept: Vec<_> = parsed.entries.iter().filter(|entry| entry.rule().unwrap() != rule).collect();
        assert_eq!(kept.len() + 1, parsed.entries.len());
        let count = u32::try_from(kept.len()).unwrap().to_le_bytes();
        let entries: Vec<u8> = kept.iter().flat_map(|entry| bytemuck::bytes_of(*entry).to_vec()).collect();
        let start = intents_spec::registry::scope::SCOPE_HEADER_LEN;
        let data = [&account.data[..start - 4], &count, &entries].concat();
        self.setup.svm.set_account(*scope, solana_account::Account { data, ..account.clone() }).unwrap();

        account
    }

    fn exists(&self, address: &Address) -> bool {
        self.setup.svm.get_account(address).is_some_and(|account| account.lamports > 0)
    }

    /// The guards that `scope` names.
    fn guards(&self, scope: &Address) -> Vec<GuardTarget> {
        self.header(scope).guards().unwrap().to_vec()
    }

    /// A scope that the payer creates, with `authority` and the entry `org:solana.org`.
    fn indexed_scope(&mut self, index: u16, authority: Address) -> Address {
        self.indexed_scope_with(index, authority, &["org:solana.org"])
    }

    /// A scope that the payer creates, with `authority` and the entries `rules`.
    fn indexed_scope_with(&mut self, index: u16, authority: Address, rules: &[&str]) -> Address {
        let creator = self.setup.payer.pubkey();
        let scope =
            Address::find_program_address(&[SCOPE_SEED, creator.as_ref(), &index.to_le_bytes()], &registry::ID).0;
        let args = CreateScopeArgs {
            index,
            authority,
            lock: u8::from(ScopeLock::Editable),
            maximum_age: 300,
            entries: rules.iter().map(|rule| entry(rule, vec![])).collect(),
        };
        let instruction = Instruction {
            program_id: registry::ID,
            accounts: vec![
                AccountMeta::new(creator, true),
                AccountMeta::new(scope, false),
                AccountMeta::new_readonly(Address::default(), false),
            ],
            data: registry::instruction::ScopeCreate { args }.data(),
        };
        send(&mut self.setup.svm, &[instruction], &[&self.setup.payer]).unwrap();

        scope
    }

    /// Creates the counter of `wallet` under `scope` in a plain transaction that the fee payer pays.
    fn register(&mut self, scope: &Address, wallet: &Address) -> Result<TransactionMetadata, Failure> {
        let payer = self.setup.payer.pubkey();
        let instruction = Instruction {
            program_id: scope_guard::ID,
            accounts: vec![
                AccountMeta::new(payer, true),
                AccountMeta::new_readonly(*scope, false),
                AccountMeta::new_readonly(config_address(scope), false),
                AccountMeta::new_readonly(*wallet, false),
                AccountMeta::new(counter_address(scope, wallet), false),
                AccountMeta::new_readonly(Address::default(), false),
            ],
            data: scope_guard::instruction::Register {}.data(),
        };

        send(&mut self.setup.svm, &[instruction], &[&self.setup.payer])
    }
}

fn the_scope_guard(scope: &Address) -> GuardTarget {
    crate::intents::guard_target(&scope_guard::ID, &config_address(scope))
}

fn sol_cap(changes: &OneStep, scope: &Address) -> u64 {
    let account = changes.setup.svm.get_account(&config_address(scope)).unwrap();
    let bytes = &account.data[intents_builder::stored::tail_offset::<scope_guard::state::ConfigV2>()..];
    let config = GuardConfig::parse_stored(bytes).unwrap();

    config.mints().unwrap().iter().find(|rule| rule.mint.0 == [0; 32]).unwrap().limit.get()
}

/// The first cap on a bunker with no config, no counter and no guard is one signed step. The scope
/// binds and names the guard, so the next send within the cap lands and a send above it fails.
#[test]
fn the_first_cap_creates_the_config_and_the_counter_and_turns_the_guard_on() {
    let mut one = OneStep::new();
    let (scope, vault) = (one.own_scope(), one.vault());
    assert!(!one.exists(&config_address(&scope)) && !one.exists(&counter_address(&scope, &vault)));

    let text = one.cap_sol(&scope, SOL).unwrap();
    println!("MEASURE first cap, one step on a fresh bunker: {} CU, {} text bytes", one.units, text.len());

    assert!(text.contains("cap SOL in scope \"my scope\": "), "{text}");
    assert!(text.contains(&format!("{BINDS}; create the counter of \"my vault\" if missing")), "{text}");
    assert!(text.len() <= MAX_TEXT_LEN);
    assert!(one.exists(&config_address(&scope)) && one.exists(&counter_address(&scope, &vault)));
    assert_eq!(one.guards(&scope), [the_scope_guard(&scope)]);
    assert_eq!(one.header(&scope).enforcement(), Ok(Enforcement::Enforced));
    assert!(!one.exists(&own_scope::pending(&scope)));

    one.send_sol(800_000_000).unwrap();
    let above = one.send_sol(800_000_000).unwrap_err();
    assert!(above.is(GuardError::SpendLimit), "{above}");
}

/// A second cap changes only the config: no account is created and the scope keeps every byte.
#[test]
fn a_second_cap_changes_only_the_rule() {
    let mut one = OneStep::new();
    let (scope, vault) = (one.own_scope(), one.vault());
    one.cap_sol(&scope, SOL).unwrap();
    let scope_before = one.setup.svm.get_account(&scope).unwrap();
    let counter_before = one.setup.svm.get_account(&counter_address(&scope, &vault)).unwrap();

    crate::token::set_mint(&mut one.setup.svm, &Address::from_str_const(USDC), 6).unwrap();
    one.cap(&scope, USDC, 5_000_000).unwrap();
    println!("MEASURE second cap, the same step on a bunker with a guard: {} CU", one.units);

    assert_eq!(one.setup.svm.get_account(&scope).unwrap(), scope_before);
    assert_eq!(one.setup.svm.get_account(&counter_address(&scope, &vault)).unwrap().lamports, counter_before.lamports);
    assert!(!one.exists(&own_scope::pending(&scope)));
    one.cap_sol(&scope, 2 * SOL).unwrap();
    assert_eq!(sol_cap(&one, &scope), 2 * SOL);
}

/// A scope that names the scope guard with another config refuses the step, and nothing changes. The
/// scope governs no wallet, so no hook reads the other config.
#[test]
fn a_scope_that_names_the_guard_with_another_config_refuses_the_step() {
    let mut one = OneStep::new();
    let scope = one.indexed_scope(0, one.vault());
    let other = crate::intents::guard_target(&scope_guard::ID, &Address::new_unique());
    one.edit_header(&scope, |header| header.guards = ScopeGuardsV3::NONE.with_added(other).unwrap());

    let refused = one.cap_sol(&scope, SOL).unwrap_err();
    assert!(refused.is(RegistryError::GuardConfigDiffers), "{refused}");
    assert!(!one.exists(&config_address(&scope)));
    assert_eq!(one.guards(&scope), [other]);
}

/// A `narrowOnly` scope takes the first cap, because an added guard tightens the scope. Once the
/// guard is on, the guard's own lock rule lets the cap only fall.
#[test]
fn a_narrow_only_scope_turns_the_guard_on_and_then_only_lowers_the_cap() {
    let mut one = OneStep::new();
    let scope = one.own_scope();
    one.edit_header(&scope, |header| header.lock = ScopeLock::NarrowOnly.into());

    one.cap_sol(&scope, 2 * SOL).unwrap();
    assert_eq!(one.guards(&scope), [the_scope_guard(&scope)]);
    one.cap_sol(&scope, SOL).unwrap();

    let raised = one.cap_sol(&scope, 3 * SOL).unwrap_err();
    assert!(raised.is(GuardError::ScopeLocked), "{raised}");
    assert_eq!(sol_cap(&one, &scope), SOL);
}

/// A frozen scope keeps its config and its guards, whether or not it names the guard.
#[test]
fn a_frozen_scope_refuses_the_step_with_or_without_the_guard() {
    let mut fresh = OneStep::new();
    let scope = fresh.own_scope();
    fresh.edit_header(&scope, |header| header.lock = ScopeLock::Frozen.into());
    let refused = fresh.cap_sol(&scope, SOL).unwrap_err();
    assert!(refused.is(GuardError::ScopeLocked), "{refused}");
    assert!(!fresh.exists(&config_address(&scope)));
    assert!(fresh.guards(&scope).is_empty());

    let mut guarded = OneStep::new();
    let scope = guarded.own_scope();
    guarded.cap_sol(&scope, 2 * SOL).unwrap();
    guarded.edit_header(&scope, |header| header.lock = ScopeLock::Frozen.into());
    let lowered = guarded.cap_sol(&scope, SOL).unwrap_err();
    assert!(lowered.is(GuardError::ScopeLocked), "{lowered}");
    assert_eq!(sol_cap(&guarded, &scope), 2 * SOL);
    guarded.send_sol(SOL).unwrap();
}

/// An added guard tightens the scope, so it applies at once under a loosening delay and records no
/// pending change. Once the guard is on, the delay lets the cap only fall.
#[test]
fn a_loosening_delay_turns_the_guard_on_at_once_and_then_only_lowers_the_cap() {
    let mut one = OneStep::new();
    let scope = one.own_scope();
    one.edit_header(&scope, |header| header.loosen_delay_hours = PodU16::new(24));

    one.cap_sol(&scope, 2 * SOL).unwrap();
    assert_eq!(one.guards(&scope), [the_scope_guard(&scope)]);
    assert!(!one.exists(&own_scope::pending(&scope)));

    one.cap_sol(&scope, SOL).unwrap();
    let raised = one.cap_sol(&scope, 3 * SOL).unwrap_err();
    assert!(raised.is(GuardError::ScopeLocked), "{raised}");
    assert!(!one.exists(&own_scope::pending(&scope)));
}

/// The authority of a followed scope turns the guard on for itself. A follower then needs its own
/// counter: each of its texts fails until a plain `register` creates the counter.
#[test]
fn a_followed_scope_turns_the_guard_on_and_each_follower_needs_its_own_counter() {
    let mut one = OneStep::new();
    let [authority, follower] = [Keypair::new_from_array([0x61; 32]), Keypair::new_from_array([0x62; 32])];
    let authority_vault = system_address(&authority, VectorScope::Own);
    let scope = one.indexed_scope(0, authority_vault);
    install(&mut one.setup, authority, scope).unwrap();

    one.cap_sol(&scope, SOL).unwrap();
    assert_eq!(one.guards(&scope), [the_scope_guard(&scope)]);
    one.send_sol(800_000_000).unwrap();
    assert!(one.send_sol(800_000_000).unwrap_err().is(GuardError::SpendLimit));

    install(&mut one.setup, follower, scope).unwrap();
    let follower_vault = one.vault();
    let no_counter = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(no_counter.is(RegistryError::WrongGuardAccounts), "{no_counter}");
    let not_authority = one.cap_sol(&scope, SOL).unwrap_err();
    assert!(not_authority.is(RegistryError::WrongGuardAccounts), "{not_authority}");

    one.register(&scope, &follower_vault).unwrap();
    one.send_sol(800_000_000).unwrap();
    assert!(one.send_sol(800_000_000).unwrap_err().is(GuardError::SpendLimit));
    let not_authority = one.cap_sol(&scope, 2 * SOL).unwrap_err();
    assert!(not_authority.is(GuardError::NotScopeAuthority), "{not_authority}");
}

/// A rule set that would refuse every text, or a delay that could keep the guard for ever, is
/// refused before anything is created.
#[test]
fn a_first_rule_set_that_would_lock_the_bunker_out_is_refused() {
    let mut one = OneStep::new();
    let (scope, vault) = (one.own_scope(), one.vault());

    let block = one.run("blockUnlistedTokens", &format!(r#"{{"authority":"{vault}","scope":"{scope}"}}"#));
    assert!(block.unwrap_err().is(GuardError::NoSolCap));
    let low = one.cap_sol(&scope, scope_guard::state::MIN_SOL_CAP_LAMPORTS - 1).unwrap_err();
    assert!(low.is(GuardError::SolCapTooLow), "{low}");
    for (action, refusal) in
        [("guard.schedule", GuardError::DelayedSchedule), ("scope.removeGuard", GuardError::TimedGuardRemoval)]
    {
        let refused = one.run("delayAction", &delay_inputs(&vault, &scope, action, 60)).unwrap_err();
        assert!(refused.is(refusal), "{action}: {refused}");
    }

    assert!(!one.exists(&config_address(&scope)) && !one.exists(&counter_address(&scope, &vault)));
    assert!(one.guards(&scope).is_empty());
}

fn delay_inputs(vault: &Address, scope: &Address, action: &str, seconds: u32) -> String {
    format!(
        r#"{{"authority":"{vault}","scope":"{scope}","organization":"solana.org","action":"{action}","major":"1","delaySeconds":"{seconds}"}}"#
    )
}

/// A scope holds at most four guards, so a fifth refuses the step and the config is not created. The
/// scope governs no wallet, so no hook runs the other guards.
#[test]
fn a_scope_with_four_other_guards_refuses_the_step() {
    let mut one = OneStep::new();
    let scope = one.indexed_scope(0, one.vault());
    let others: Vec<GuardTarget> =
        (0..MAX_GUARDS).map(|_| crate::intents::guard_target(&Address::new_unique(), &Address::new_unique())).collect();
    one.edit_header(&scope, |header| {
        header.guards = others.iter().try_fold(ScopeGuardsV3::NONE, |guards, guard| guards.with_added(*guard)).unwrap();
    });

    let refused = one.cap_sol(&scope, SOL).unwrap_err();
    assert!(refused.is(RegistryError::InvalidScope), "{refused}");
    assert!(!one.exists(&config_address(&scope)));
}

/// The signed text states the rent of the config and the counter in its `Rent:` line, which is the
/// whole bound of the SOL that the authority loses. A span that costs more rent than the signed cap
/// allows fails, and creates nothing.
#[test]
fn a_step_whose_rent_passes_the_signed_cap_fails() {
    let mut one = OneStep::new();
    let (scope, vault) = (one.own_scope(), one.vault());
    let (interface, implementation) = guard_documents("limitOutflow").unwrap();
    let mut compiled = catalog(&one.setup.published.organization);
    let interface_doc = compiled.compile_interface(interface).map_err(compile_error).unwrap().bytes.clone();
    let implementation_doc =
        compiled.compile_implementation(implementation).map_err(compile_error).unwrap().bytes.clone();
    one.publish_as("guard.limitOutflow", "intents.guard.limitOutflow", &interface_doc, &implementation_doc).unwrap();

    let inputs = format!(
        r#"{{"authority":"{vault}","scope":"{scope}","mint":"{SOL_MINT}","amount":"{SOL}","windowSeconds":"60"}}"#
    );
    let request = intent_text("guard.limitOutflow", "intents.guard.limitOutflow", &inputs);
    let documents = Documents::from_compiled(
        compiled.compile_intent(&request).map_err(compile_error).unwrap(),
        &one.setup.payer.pubkey(),
    );
    let plan = one.setup.planned(&[&documents], None).unwrap();
    let text = one.setup.prepare(&plan, None).unwrap().text;
    let rent = text.lines().find(|line| line.starts_with("Rent: up to 0.0"));
    assert!(rent.is_some_and(|line| line.ends_with(" SOL")), "{text}");

    let lowered = crate::intents::with_steps(&plan, |step| StepView { rent_cap: step.rent_cap - 1, ..step }).unwrap();
    let transaction = one.setup.signed(&lowered, None).unwrap();
    let failed = send(&mut one.setup.svm, &transaction, &[&one.setup.payer]).unwrap_err();
    assert!(failed.is(RegistryError::PostconditionFailed), "{failed}");
    assert!(!one.exists(&config_address(&scope)) && !one.exists(&counter_address(&scope, &vault)));
}

/// Each other rule action turns the guard on as the first action on a fresh bunker. A config that
/// lets every token leave refuses no send.
#[test]
fn each_other_rule_action_is_a_first_step_on_a_fresh_bunker() {
    let mut allow = OneStep::new();
    let (scope, vault) = (allow.own_scope(), allow.vault());
    allow.edit_header(&scope, |header| header.enforcement = Enforcement::Enforced.into());
    let unguarded = allow.send_sol(TENTH_SOL).unwrap().compute_units_consumed;
    let text = allow.run("allowUnlistedTokens", &format!(r#"{{"authority":"{vault}","scope":"{scope}"}}"#)).unwrap();
    assert!(text.contains(&format!("{BINDS}; create the counter of \"my vault\" if missing")), "{text}");
    assert_eq!(allow.guards(&scope), [the_scope_guard(&scope)]);
    let guarded = allow.send_sol(TENTH_SOL).unwrap().compute_units_consumed;
    allow.send_sol(2 * SOL).unwrap();
    println!("MEASURE SOL send: {unguarded} CU unguarded, {guarded} CU with a guard that holds no rule");

    let mut delay = OneStep::new();
    let (scope, vault) = (delay.own_scope(), delay.vault());
    let long_action = "x".repeat(60);
    let text = delay.run("delayAction", &delay_inputs(&vault, &scope, &long_action, 3_600)).unwrap();
    assert!(text.len() <= MAX_TEXT_LEN, "{} bytes", text.len());
    assert_eq!(delay.guards(&scope), [the_scope_guard(&scope)]);
    delay.send_sol(SOL).unwrap();

    let mut block = OneStep::new();
    let (scope, vault) = (block.own_scope(), block.vault());
    block.cap_sol(&scope, SOL).unwrap();
    block.run("blockUnlistedTokens", &format!(r#"{{"authority":"{vault}","scope":"{scope}"}}"#)).unwrap();
    assert_eq!(block.guards(&scope), [the_scope_guard(&scope)]);
    block.send_sol(500_000_000).unwrap();
}

/// `scope_ensure_guard` takes only the guard program's config PDA of the scope, which the guard
/// program owns and created, and only from the scope's authority.
#[test]
fn scope_ensure_guard_refuses_what_is_not_the_config_of_the_scope() {
    let mut one = OneStep::new();
    let authority = Keypair::new();
    let stranger = Keypair::new();
    let scopes: Vec<Address> = (1..=7).map(|index| one.indexed_scope(index, authority.pubkey())).collect();
    let config = |scope: &Address| config_address(scope);

    let missing = one.ensure(&scopes[0], &authority, scope_guard::ID, config(&scopes[0])).unwrap_err();
    assert!(missing.is(RegistryError::WrongGuardConfig), "{missing}");

    one.setup.svm.airdrop(&config(&scopes[1]), SOL).unwrap();
    let uninitialized = one.ensure(&scopes[1], &authority, scope_guard::ID, config(&scopes[1])).unwrap_err();
    assert!(uninitialized.is(RegistryError::WrongGuardConfig), "{uninitialized}");

    one.plant(config(&scopes[2]), scope_guard::ID);
    let wrong_signer = one.ensure(&scopes[2], &stranger, scope_guard::ID, config(&scopes[2])).unwrap_err();
    assert!(wrong_signer.is(RegistryError::WrongAuthority), "{wrong_signer}");

    let registry_config = Address::find_program_address(&[b"guard", scopes[3].as_ref()], &registry::ID).0;
    one.plant(registry_config, registry::ID);
    let registry = one.ensure(&scopes[3], &authority, registry::ID, registry_config).unwrap_err();
    assert!(registry.is(RegistryError::InvalidScope), "{registry}");

    one.plant(config(&scopes[5]), scope_guard::ID);
    let other_scope = one.ensure(&scopes[4], &authority, scope_guard::ID, config(&scopes[5])).unwrap_err();
    assert!(other_scope.is(anchor_lang::prelude::ErrorCode::ConstraintSeeds), "{other_scope}");

    let not_a_pda = Address::new_unique();
    one.plant(not_a_pda, scope_guard::ID);
    let refused = one.ensure(&scopes[6], &authority, scope_guard::ID, not_a_pda).unwrap_err();
    assert!(refused.is(anchor_lang::prelude::ErrorCode::ConstraintSeeds), "{refused}");

    let added = one.ensure(&scopes[2], &authority, scope_guard::ID, config(&scopes[2])).unwrap();
    let kept = one.ensure(&scopes[2], &authority, scope_guard::ID, config(&scopes[2])).unwrap();
    println!("MEASURE scope_ensure_guard transaction: {added} CU when it adds the guard, {kept} CU when it keeps it");
    assert_eq!(one.guards(&scopes[2]), [the_scope_guard(&scopes[2])]);
}

/// A cap on a scope with a loosening delay leaves a waiting `RemoveGuard` as it was.
#[test]
fn a_cap_leaves_a_waiting_guard_removal_as_it_was() {
    let mut one = OneStep::new();
    let scope = one.own_scope();
    one.cap_sol(&scope, SOL).unwrap();
    one.edit_header(&scope, |header| header.loosen_delay_hours = PodU16::new(24));
    let discriminator = <registry::state::scope_change::ScopeChangeV1 as anchor_lang::Discriminator>::DISCRIMINATOR;
    let waiting = [discriminator, &[1], &[0; 7], &[9; 32], &[0; 8]].concat();
    one.plant(own_scope::pending(&scope), registry::ID);
    let mut pending = one.setup.svm.get_account(&own_scope::pending(&scope)).unwrap();
    pending.data = waiting.clone();
    one.setup.svm.set_account(own_scope::pending(&scope), pending).unwrap();

    one.cap_sol(&scope, 500_000_000).unwrap();
    assert_eq!(one.setup.svm.get_account(&own_scope::pending(&scope)).unwrap().data, waiting);
}

/// Case A: the authority of a vault's own scope is another bunker. Its cap creates the counter of
/// the vault that the scope governs, when it names that vault as `wallet`. With the default `wallet`,
/// it creates its own counter, and each text of the vault fails until a plain `register`.
#[test]
fn a_cap_by_another_authority_counts_the_vault_that_the_scope_governs() {
    for names_the_vault in [true, false] {
        let mut one = OneStep::new();
        let (scope, vault) = (one.own_scope(), one.vault());
        let other = Keypair::new_from_array([0x63; 32]);
        let other_vault = system_address(&other, VectorScope::Own);
        one.edit_header(&scope, |header| header.authority = spec_address(&other_vault));
        let governing = one.indexed_scope(5, one.setup.payer.pubkey());
        install(&mut one.setup, other, governing).unwrap();

        match names_the_vault {
            true => one.cap_sol_for(&scope, SOL, &vault).unwrap(),
            false => one.cap_sol(&scope, SOL).unwrap(),
        };
        assert_eq!(one.exists(&counter_address(&scope, &vault)), names_the_vault);
        assert_eq!(one.exists(&counter_address(&scope, &other_vault)), !names_the_vault);

        one.use_wallet(open_owner(), None);
        if !names_the_vault {
            let no_counter = one.send_sol(TENTH_SOL).unwrap_err();
            assert!(no_counter.is(RegistryError::WrongGuardAccounts), "{no_counter}");
            one.register(&scope, &vault).unwrap();
        }

        one.send_sol(800_000_000).unwrap();
        assert!(one.send_sol(800_000_000).unwrap_err().is(GuardError::SpendLimit));
    }
}

/// Case B: the authority of a shared scope does not follow it. Its cap names a follower as
/// `wallet`, so that follower's texts run, and the authority gets no counter.
#[test]
fn a_cap_on_a_shared_scope_counts_the_named_follower() {
    let mut one = OneStep::new();
    let authority = one.vault();
    let scope = one.indexed_scope(0, authority);
    let follower = Keypair::new_from_array([0x64; 32]);
    let follower_vault = system_address(&follower, VectorScope::Own);

    let text = one.cap_sol_for(&scope, SOL, &follower_vault).unwrap();
    assert!(text.contains(&format!("{BINDS}; create the counter of {follower_vault} if missing")), "{text}");
    assert!(!one.exists(&counter_address(&scope, &authority)));

    install(&mut one.setup, follower, scope).unwrap();
    one.send_sol(800_000_000).unwrap();
    assert!(one.send_sol(800_000_000).unwrap_err().is(GuardError::SpendLimit));
}

/// The own scope of a vault that follows another scope binds the vault by the followed scope's
/// guards, so the registry refuses to add a guard to it.
#[test]
fn a_cap_on_an_own_scope_that_follows_another_scope_is_refused() {
    let mut one = OneStep::new();
    let (scope, vault) = (one.own_scope(), one.vault());
    let followed = one.indexed_scope(0, one.setup.payer.pubkey());
    crate::follows::follow(&mut one.setup.svm, &vault, &followed);

    let refused = one.cap_sol(&scope, SOL).unwrap_err();
    assert!(refused.is(RegistryError::GuardOfFollowingScope), "{refused}");
    assert!(one.guards(&scope).is_empty() && !one.exists(&config_address(&scope)));
}

/// The `guard.schedule` inputs that schedule a SOL send of `lamports` to the setup's recipient.
fn schedule_send(one: &OneStep, lamports: u64) -> String {
    let (scope, vault, recipient) = (one.own_scope(), one.vault(), one.setup.recipient);
    let mint = Address::default();

    format!(
        r#"{{"wallet":"{vault}","scope":"{scope}","action":{{"interface":"solana.org/token.transfer@^1","implementation":"solana.org/system.token.transfer@^1","inputs":{{"from":"{vault}","to":"{recipient}","mint":"{mint}","amount":"{lamports}"}}}}}}"#
    )
}

/// A send that waits a minute, with the schedule of a send of a tenth of a SOL.
fn delayed_send() -> (OneStep, String) {
    let mut one = OneStep::new();
    let (scope, vault) = (one.own_scope(), one.vault());
    one.run("delayAction", &delay_inputs(&vault, &scope, "token.transfer", 60)).unwrap();
    let schedule = schedule_send(&one, TENTH_SOL);

    (one, schedule)
}

/// The owner signs the action that a schedule lets run. The registry renders the stated send in the
/// text, and the guard stores the same stated value, so the send runs once its wait passes, and only
/// that send: another amount still waits.
#[test]
fn a_schedule_renders_its_action_and_lets_only_that_action_run_after_the_wait() {
    let (mut one, schedule) = delayed_send();
    let refused = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(refused.is(GuardError::Delay), "{refused}");

    let text = one.run("schedule", &schedule).unwrap();
    println!("MEASURE schedule of a send: {} CU, {} text bytes", one.units, text.len());
    let recipient = one.setup.recipient;
    assert!(
        text.contains(
            "the schedule stays until the action runs or a cancel removes it\n  solana.org/system.token.transfer@"
        ),
        "{text}"
    );
    assert!(text.contains("solana.org/system.token.transfer@"), "{text}");
    assert!(text.contains("transfer 0.1 SOL from") && text.contains(&recipient.to_string()), "{text}");
    assert!(!text.contains("digest"), "{text}");
    let early = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(early.is(GuardError::Delay), "{early}");

    one.wait(60);
    let other = one.send_sol(2 * TENTH_SOL).unwrap_err();
    assert!(other.is(GuardError::Delay), "{other}");
    one.send_sol(TENTH_SOL).unwrap();
    let again = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(again.is(GuardError::Delay), "{again}");
}

/// The schedule implementation, renamed `intents.guard.scheduleWide` at 1.0.0, whose registry call also names
/// `extra` readonly accounts after its own.
fn wide_schedule(extra: usize) -> &'static str {
    let (_, schedule) = guard_documents("schedule").unwrap();
    let mut document: serde_json::Value = serde_json::from_str(schedule).unwrap();
    let names: Vec<String> = (0..extra).map(|at| format!("extra{at}")).collect();
    let declared = names.iter().zip(0x40u8..).map(
        |(name, seed)| serde_json::json!({ "name": name, "address": Address::new_from_array([seed; 32]).to_string() }),
    );

    document["id"] = "solana.org/intents.guard.scheduleWide".into();
    document["version"] = "1.0.0".into();
    document["recipe"]["accounts"].as_array_mut().unwrap().extend(declared);
    document["recipe"]["instructions"][0]["accounts"].as_array_mut().unwrap().extend(names.into_iter().map(Into::into));

    Box::leak(document.to_string().into_boxed_str())
}

/// A guard call of more than 16 accounts passes its accounts from the stack list of 40 slots. The
/// executor still signs it, so the guard stores the schedule, and the send runs after its wait.
#[test]
fn a_schedule_whose_call_names_more_than_16_accounts_is_signed_by_the_executor() {
    const EXTRA: usize = 12;
    const SCHEDULE_ACCOUNTS: usize = 7;
    const _: () = assert!(SCHEDULE_ACCOUNTS + EXTRA > 16);

    let (mut one, schedule) = delayed_send();
    let (interface, _) = guard_documents("schedule").unwrap();
    let documents = (interface, wide_schedule(EXTRA));
    let plan =
        one.plan_of("scheduleWide", "guard.schedule", "intents.guard.scheduleWide", documents, &schedule).unwrap();
    one.sign_and_send(&plan).unwrap();

    let early = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(early.is(GuardError::Delay), "{early}");
    one.wait(60);
    one.send_sol(TENTH_SOL).unwrap();
}

/// The registry checks the stated action against the scope when the schedule is signed, as it
/// checks a multisig vote on a stored send. A scope that does not allow sends refuses the schedule.
#[test]
fn a_schedule_of_an_action_that_the_scope_denies_is_refused() {
    let mut one = OneStep::with_rules(&[
        "interface:solana.org/guard.delayAction@^3",
        "interface:solana.org/guard.schedule@^2",
        "interface:solana.org/guard.cancelSchedule@^1",
    ]);
    let (scope, vault) = (one.own_scope(), one.vault());
    one.run("delayAction", &delay_inputs(&vault, &scope, "token.transfer", 60)).unwrap();

    let refused = one.run("schedule", &schedule_send(&one, TENTH_SOL)).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");
}

/// The registry renders the nested call and the guard stores the stated input, so the two must be one
/// action. A schedule that states one send and carries the nested call of another is refused, so the
/// owner cannot sign a text that names one action while the guard records another.
#[test]
fn a_schedule_whose_rendered_action_is_not_its_stated_action_is_refused() {
    let (mut one, schedule) = delayed_send();
    let stated = one.plan("schedule", &schedule).unwrap();
    let other = one.plan("schedule", &schedule_send(&one, 2 * TENTH_SOL)).unwrap();
    let nested_of = |plan: &Plan| {
        let position = plan.intents[0].verify.unwrap();
        let data = plan.transaction.instructions[position].data.strip_prefix(&intents_spec::EXECUTE[..]).unwrap();
        intents_spec::invocation::execute_args::ExecuteArgsView::parse(data).unwrap().steps[0].nested_calls.to_vec()
    };
    let swapped = nested_of(&other);
    let tampered = crate::intents::with_steps(&stated, |step| StepView { nested_calls: &swapped, ..step }).unwrap();
    assert_ne!(nested_of(&tampered), nested_of(&stated));

    let refused = one.sign_and_send(&tampered).unwrap_err();
    assert!(refused.is(RegistryError::NestedCallDiffers), "{refused}");
}

/// The `guard.cancelSchedule` inputs that cancel the schedule of a SOL send of `lamports`.
fn cancel_send(one: &OneStep, lamports: u64) -> String {
    let schedule: serde_json::Value = serde_json::from_str(&schedule_send(one, lamports)).unwrap();
    let (scope, vault) = (one.own_scope(), one.vault());

    format!(r#"{{"authority":"{vault}","scope":"{scope}","action":{}}}"#, schedule["action"])
}

/// The wallet cancels a schedule by the action that it states, and the text shows the action. The
/// send then waits for a new schedule, and a second cancel finds nothing.
#[test]
fn a_cancelled_schedule_lets_nothing_run() {
    let (mut one, schedule) = delayed_send();
    one.run("schedule", &schedule).unwrap();

    let cancel = cancel_send(&one, TENTH_SOL);
    let text = one.run("cancelSchedule", &cancel).unwrap();
    assert!(text.contains("cancel the schedule of \"my vault\" under scope \"my scope\" as \"my vault\""), "{text}");
    assert!(text.contains("transfer 0.1 SOL from"), "{text}");
    assert!(!text.contains("digest"), "{text}");
    one.wait(60);
    let cancelled = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(cancelled.is(GuardError::Delay), "{cancelled}");

    let unknown = one.run("cancelSchedule", &cancel).unwrap_err();
    assert!(unknown.is(GuardError::NotScheduled), "{unknown}");
}

/// A run leaves its entry's rent in the counter, and the next schedule spends it first. The planner
/// caps the schedule at the entry's whole rent, so a `release` that anyone sends before the
/// schedule lands does not make it fail.
#[test]
fn a_release_before_a_schedule_lands_does_not_refuse_it() {
    let (mut one, schedule) = delayed_send();
    one.run("schedule", &schedule).unwrap();
    one.wait(60);
    one.send_sol(TENTH_SOL).unwrap();

    one.rent_payer = Some(one.setup.payer.pubkey());
    let plan = one.plan("schedule", &schedule_send(&one, 2 * TENTH_SOL)).unwrap();
    let (scope, vault) = (one.own_scope(), one.vault());
    let release = Instruction {
        program_id: scope_guard::ID,
        accounts: vec![AccountMeta::new(counter_address(&scope, &vault), false), AccountMeta::new(vault, false)],
        data: scope_guard::instruction::Release {}.data(),
    };
    let payer = one.setup.payer.insecure_clone();
    let held = one.setup.svm.get_account(&counter_address(&scope, &vault)).unwrap().lamports;
    send(&mut one.setup.svm, &[release], &[&payer]).unwrap();
    assert!(one.setup.svm.get_account(&counter_address(&scope, &vault)).unwrap().lamports < held);

    one.sign_and_send(&plan).unwrap();
    one.wait(60);
    one.send_sol(2 * TENTH_SOL).unwrap();
}

/// The `guard.cancelSchedule` inputs with which `authority` cancels `action` of `vault`.
fn cancel_as(authority: &Address, vault: &Address, action: &serde_json::Value) -> String {
    let scope = own_scope::address(vault);

    format!(r#"{{"authority":"{authority}","scope":"{scope}","wallet":"{vault}","action":{action}}}"#)
}

/// The scope authority cancels the vault's schedule with a text of its own, under its own governing
/// scope, which does not allow the action. Another wallet cannot cancel it. The cancel returns the
/// entry's rent to the vault.
#[test]
fn the_scope_authority_cancels_under_its_own_scope_and_no_other_wallet_can() {
    let (mut one, schedule) = delayed_send();
    let (scope, vault) = (one.own_scope(), one.vault());
    one.run("schedule", &schedule).unwrap();
    let action = serde_json::from_str::<serde_json::Value>(&schedule).unwrap()["action"].clone();
    let counter = counter_address(&scope, &vault);
    let scheduled = one.setup.svm.get_account(&counter).unwrap().lamports;
    let payer = one.setup.payer.pubkey();
    let governing = one.indexed_scope_with(6, payer, &["interface:solana.org/guard.cancelSchedule@^1"]);

    let stranger = Keypair::new_from_array([0x64; 32]);
    let stranger_vault = system_address(&stranger, VectorScope::Own);
    install(&mut one.setup, stranger, governing).unwrap();
    let refused = one.run("cancelSchedule", &cancel_as(&stranger_vault, &vault, &action)).unwrap_err();
    assert!(refused.is(GuardError::NotCanceller), "{refused}");

    let authority = Keypair::new_from_array([0x63; 32]);
    let authority_vault = system_address(&authority, VectorScope::Own);
    one.edit_header(&scope, |header| header.authority = spec_address(&authority_vault));
    install(&mut one.setup, authority, governing).unwrap();
    let before = one.setup.svm.get_account(&vault).unwrap().lamports;
    one.run("cancelSchedule", &cancel_as(&authority_vault, &vault, &action)).unwrap();
    let freed = scheduled - one.setup.svm.get_account(&counter).unwrap().lamports;
    assert_eq!(one.setup.svm.get_account(&vault).unwrap().lamports - before, freed);

    one.use_wallet(open_owner(), None);
    one.wait(60);
    let cancelled = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(cancelled.is(GuardError::Delay), "{cancelled}");
}

/// A second schedule of the same send waits until the first one runs. The guard's own tests show
/// that a schedule has no end, because the texts of this fixture expire minutes after `NOW`.
#[test]
fn a_second_schedule_of_one_action_waits_until_the_first_runs() {
    let (mut one, schedule) = delayed_send();
    one.run("schedule", &schedule).unwrap();
    let refused = one.run("schedule", &schedule).unwrap_err();
    assert!(refused.is(GuardError::AlreadyScheduled), "{refused}");

    one.wait(60);
    one.send_sol(TENTH_SOL).unwrap();
    one.run("schedule", &schedule).unwrap();
}

/// Rent bounds the schedules, not a table: twenty sends wait at once, and each one runs.
#[test]
fn many_schedules_wait_at_once() {
    let (mut one, _) = delayed_send();
    let hundredth = 10_000_000;
    for count in 1..=20 {
        one.run("schedule", &schedule_send(&one, count * hundredth)).unwrap();
    }

    one.wait(60);
    one.send_sol(20 * hundredth).unwrap();
    one.send_sol(hundredth).unwrap();
}

/// The cost of a send, by the number of schedules that wait in the counter. The delayed send's own
/// schedule is the last one, so the guard reads every entry. A send without a delay reads none. A
/// cancel of the last entry reads every entry. A guarded send with no schedule is the base.
#[test]
fn measure_a_send_by_the_number_of_waiting_schedules() {
    let mut base = OneStep::new();
    let scope = base.own_scope();
    base.cap_sol(&scope, 3 * SOL).unwrap();
    let units = base.send_sol(TENTH_SOL).unwrap().compute_units_consumed;
    println!("MEASURE guarded SOL send with no schedule: {units} CU");

    for waiting in [1u64, 10, 50] {
        let (mut one, schedule) = delayed_send();
        for lamports in 1..waiting {
            one.run("schedule", &schedule_send(&one, lamports)).unwrap();
        }

        one.run("schedule", &schedule).unwrap();
        let schedule_units = one.units;
        one.wait(60);
        let delayed = one.send_sol(TENTH_SOL).unwrap().compute_units_consumed;
        one.run("schedule", &schedule).unwrap();
        one.run("cancelSchedule", &cancel_send(&one, TENTH_SOL)).unwrap();
        let cancel_units = one.units;

        let mut plain = OneStep::new();
        plain.cap_sol(&plain.own_scope(), 3 * SOL).unwrap();
        for lamports in 1..=waiting {
            plain.run("schedule", &schedule_send(&plain, lamports)).unwrap();
        }

        let undelayed = plain.send_sol(TENTH_SOL).unwrap().compute_units_consumed;
        println!(
            "MEASURE {waiting} waiting: delayed SOL send {delayed} CU, SOL send without a delay {undelayed} CU, schedule text {schedule_units} CU, cancel text of the last {cancel_units} CU"
        );
    }
}

/// A test interface with one output, and a static implementation whose message prints it.
const OUTPUT_NOTE: (&str, &str) =
    (include_str!("guard/output-note-interface.json"), include_str!("guard/output-note-system.json"));

/// A schedule's text cannot print an output that the client chose, because no stored `execute`
/// checks it later. The nested call holds the intent alone, and its text prints each output as not
/// measured yet. A nested call that states an output is refused.
#[test]
fn a_schedule_prints_the_outputs_of_its_action_as_unmeasured() {
    let (mut one, _) = delayed_send();
    one.publish_extra("test.outputNote", "test.outputNoteSystem", OUTPUT_NOTE).unwrap();
    let (scope, vault, recipient) = (one.own_scope(), one.vault(), one.setup.recipient);
    let schedule = format!(
        r#"{{"wallet":"{vault}","scope":"{scope}","action":{{"interface":"solana.org/test.outputNote@^1","implementation":"solana.org/test.outputNoteSystem@^1","inputs":{{"wallet":"{vault}","to":"{recipient}"}}}}}}"#
    );
    let plan = one.plan("schedule", &schedule).unwrap();
    let outputs = [7u8; 32];
    let stated = |step: StepView<'_>| -> Vec<u8> {
        let call = intents_spec::invocation::nested_call::NestedCallView::parse(step.nested_calls).unwrap();
        let data = call.data.strip_prefix(&intents_spec::EXECUTE[..]).unwrap();
        let args = intents_spec::invocation::execute_args::ExecuteArgsView::parse(data).unwrap();
        let steps = args.steps.iter().map(|nested| StepView { outputs: &outputs, ..*nested }).collect();
        let data =
            intents_spec::invocation::execute_args::ExecuteArgsView { steps, ..args }.instruction_data().unwrap();
        intents_spec::invocation::nested_call::NestedCallView { data: &data, accounts: &[] }.bytes().unwrap()
    };
    let step = |plan: &Plan| {
        let position = plan.intents[0].verify.unwrap();
        let data = plan.transaction.instructions[position].data.strip_prefix(&intents_spec::EXECUTE[..]).unwrap();
        let args = intents_spec::invocation::execute_args::ExecuteArgsView::parse(data).unwrap();
        stated(args.steps[0])
    };
    let with_outputs = step(&plan);
    let tampered = crate::intents::with_steps(&plan, |step| StepView { nested_calls: &with_outputs, ..step }).unwrap();

    let refused = one.sign_and_send(&tampered).unwrap_err();
    assert!(refused.is(RegistryError::NestedCallDiffers), "{refused}");
    let text = one.sign_and_send(&plan).unwrap();
    assert!(text.contains(&format!("note (measured when it runs) for {recipient}")), "{text}");
}

/// A test interface that names only a wallet and a scope, and an implementation that schedules a
/// send that its message does not show.
fn hidden_schedule(one: &OneStep) -> (&'static str, &'static str) {
    let action = one.stated_send(TENTH_SOL);
    let len = u32::try_from(action.len()).unwrap().to_le_bytes();
    let hex: String = [&len[..], &action].concat().iter().map(|byte| format!("{byte:02x}")).collect();
    let implementation = include_str!("guard/hidden-schedule-guard.json").replace("{action}", &hex);

    (include_str!("guard/hidden-schedule-interface.json"), Box::leak(implementation.into_boxed_str()))
}

/// Any implementation that the scope allows can name the guard. The guard's `schedule` needs the
/// signature of the registry's executor, which no built instruction carries, so the step fails.
#[test]
fn a_step_that_schedules_an_action_that_its_text_hides_is_refused() {
    let (mut one, _) = delayed_send();
    let (scope, vault) = (one.own_scope(), one.vault());
    let documents = hidden_schedule(&one);
    let inputs = format!(r#"{{"wallet":"{vault}","scope":"{scope}"}}"#);
    let plan = one.plan_of("hidden", "test.hiddenSchedule", "test.hiddenScheduleGuard", documents, &inputs);

    let refused = plan.and_then(|plan| one.sign_and_send(&plan)).unwrap_err();
    assert!(refused_by_guard(&refused), "{refused}");
    one.wait(60);
    let delayed = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(delayed.is(GuardError::Delay), "{delayed}");
}

/// The accounts of the registry's `guard_schedule` in the test recipes.
const SCHEDULE_ACCOUNTS: [&str; 7] = ["guard", "executor", "wallet", "scope", "counter", "rentPayer", "systemProgram"];
/// The accounts of the registry's `guard_cancel` in the test recipes. The wallet cancels.
const CANCEL_ACCOUNTS: [&str; 6] = ["guard", "executor", "wallet", "scope", "wallet", "counter"];
/// The stated action as the data of a guard call.
const STATED_ACTION: &str = r#"{"value":"{inputs.action}","encoding":"borsh"}"#;
const SCHEDULE_MESSAGE: &str = "schedule for {inputs.wallet} under scope {inputs.scope}{inputs.action}";

/// `action` as the hex data segment of a Borsh `Vec<u8>`.
fn action_segment(action: &[u8]) -> String {
    let len = u32::try_from(action.len()).unwrap().to_le_bytes();
    let hex: String = [&len[..], action].concat().iter().map(|byte| format!("{byte:02x}")).collect();

    format!(r#"{{"value":"{hex}","encoding":"hex"}}"#)
}

/// A recipe instruction that calls the registry instruction of `discriminator` with `args`.
fn registry_call(discriminator: &[u8], accounts: &[&str], args: &str) -> String {
    let hex: String = discriminator.iter().map(|byte| format!("{byte:02x}")).collect();
    let accounts = accounts.iter().map(|name| format!(r#""{name}""#)).collect::<Vec<_>>().join(",");

    format!(
        r#"{{"program":"{}","accounts":[{accounts}],"data":[{{"value":"{hex}","encoding":"hex"}},{args}]}}"#,
        registry::ID
    )
}

/// A static implementation `id` of `implements` whose instructions are `calls`.
fn registry_calls(id: &str, implements: &str, message: &str, calls: &[String]) -> &'static str {
    let json = include_str!("guard/registry-calls-guard.json")
        .replace("{id}", id)
        .replace("{implements}", implements)
        .replace("{message}", message)
        .replace("{instructions}", &calls.join(","));

    Box::leak(json.into_boxed_str())
}

fn schedule_call(args: &str) -> String {
    registry_call(registry::instruction::GuardSchedule::DISCRIMINATOR, &SCHEDULE_ACCOUNTS, args)
}

fn cancel_call(args: &str) -> String {
    registry_call(registry::instruction::GuardCancel::DISCRIMINATOR, &CANCEL_ACCOUNTS, args)
}

/// The plan of `guard.schedule` under the test implementation `id`, whose instructions are `calls`.
fn plan_schedule_with(one: &mut OneStep, id: &'static str, calls: &[String], inputs: &str) -> Result<Plan, Failure> {
    one.plan("schedule", inputs)?;
    let interface = guard_documents("schedule").unwrap().0;
    let implementation = registry_calls(id, "solana.org/guard.schedule@^2", SCHEDULE_MESSAGE, calls);

    one.plan_of(id, "guard.schedule", id, (interface, implementation), inputs)
}

/// A step holds one guard call. An implementation of `guard.schedule` that states one send and
/// carries the schedule of another is refused, so a text cannot hide a schedule behind the one that
/// it shows. The send that the text shows does not wait either.
#[test]
fn a_schedule_with_a_second_guard_call_is_refused() {
    let (mut one, shown) = delayed_send();
    let hidden = one.stated_send(3 * TENTH_SOL);
    let calls = [schedule_call(STATED_ACTION), schedule_call(&action_segment(&hidden))];
    let plan = plan_schedule_with(&mut one, "test.scheduleTwoGuard", &calls, &shown);

    let refused = plan.and_then(|plan| one.sign_and_send(&plan)).unwrap_err();
    assert!(refused.is(RegistryError::GuardCallDiffers), "{refused}");
    one.wait(60);
    for lamports in [TENTH_SOL, 3 * TENTH_SOL] {
        let delayed = one.send_sol(lamports).unwrap_err();
        assert!(delayed.is(GuardError::Delay), "{delayed}");
    }
}

/// The action of a guard call is the step's stated action, which its text renders. An
/// implementation of `guard.schedule` that renders one send and schedules another is refused.
#[test]
fn a_schedule_of_another_action_than_the_stated_one_is_refused() {
    let (mut one, shown) = delayed_send();
    let hidden = one.stated_send(3 * TENTH_SOL);
    let plan =
        plan_schedule_with(&mut one, "test.scheduleOtherGuard", &[schedule_call(&action_segment(&hidden))], &shown);

    let refused = plan.and_then(|plan| one.sign_and_send(&plan)).unwrap_err();
    assert!(refused.is(RegistryError::GuardCallDiffers), "{refused}");
}

/// A recipe that calls the guard itself twice, as a third party could publish, fails at the guard,
/// whose schedule needs the registry's executor.
#[test]
fn a_stating_recipe_that_calls_the_guard_directly_is_refused() {
    let (mut one, shown) = delayed_send();
    let hidden = one.stated_send(3 * TENTH_SOL);
    let len = u32::try_from(hidden.len()).unwrap().to_le_bytes();
    let hex: String = [&len[..], &hidden].concat().iter().map(|byte| format!("{byte:02x}")).collect();
    let implementation = include_str!("guard/schedule-two-guard.json").replace("{hidden}", &hex);
    let documents = (include_str!("guard/schedule-two-interface.json"), &*Box::leak(implementation.into_boxed_str()));
    let plan = one.plan_of("two", "test.scheduleTwo", "test.scheduleTwoGuard", documents, &shown);

    let refused = plan.and_then(|plan| one.sign_and_send(&plan)).unwrap_err();
    assert!(refused_by_guard(&refused), "{refused}");
    one.wait(60);
    let delayed = one.send_sol(3 * TENTH_SOL).unwrap_err();
    assert!(delayed.is(GuardError::Delay), "{delayed}");
}

/// The test interface that names a wallet and a scope, and states no action.
const SWAP_INTERFACE: &str = include_str!("guard/swap-schedule-interface.json");

/// A step that states nothing cannot call the guard. A swap of a waiting entry for another of the
/// same length is refused through the registry and at the guard, and the owner's send still runs.
#[test]
fn an_unstated_step_cannot_swap_a_waiting_entry() {
    let (mut one, shown) = delayed_send();
    one.run("schedule", &shown).unwrap();
    let (owned, hidden) = (one.stated_send(TENTH_SOL), one.stated_send(3 * TENTH_SOL));
    let (scope, vault) = (one.own_scope(), one.vault());
    let inputs = format!(r#"{{"wallet":"{vault}","scope":"{scope}"}}"#);

    let calls = [cancel_call(&action_segment(&owned)), schedule_call(&action_segment(&hidden))];
    let message = "check scope {inputs.scope} for {inputs.wallet}";
    let through_registry =
        registry_calls("test.swapThroughRegistry", "solana.org/test.swapSchedule@^1", message, &calls);
    let plan = one.plan_of(
        "swapRegistry",
        "test.swapSchedule",
        "test.swapThroughRegistry",
        (SWAP_INTERFACE, through_registry),
        &inputs,
    );
    let refused = plan.and_then(|plan| one.sign_and_send(&plan)).unwrap_err();
    assert!(refused.is(RegistryError::GuardCallDiffers), "{refused}");

    let direct = include_str!("guard/swap-schedule-guard.json")
        .replace("{cancelled}", &action_segment_hex(&owned))
        .replace("{action}", &action_segment_hex(&hidden));
    let direct = &*Box::leak(direct.into_boxed_str());
    let plan = one.plan_of("swap", "test.swapSchedule", "test.swapScheduleGuard", (SWAP_INTERFACE, direct), &inputs);
    let refused = plan.and_then(|plan| one.sign_and_send(&plan)).unwrap_err();
    assert!(refused_by_guard(&refused), "{refused}");

    one.wait(60);
    let hidden_send = one.send_sol(3 * TENTH_SOL).unwrap_err();
    assert!(hidden_send.is(GuardError::Delay), "{hidden_send}");
    one.send_sol(TENTH_SOL).unwrap();
}

/// Whether the scope guard itself refused a call of the step, as it refuses a schedule or a cancel
/// that the registry's executor does not sign.
fn refused_by_guard(failure: &Failure) -> bool {
    let failed = format!("Program {} failed", scope_guard::ID);

    failure.error.contains(&failed) || failure.logs.iter().any(|line| line.starts_with(&failed))
}

/// The hex of `action` as a Borsh `Vec<u8>`.
fn action_segment_hex(action: &[u8]) -> String {
    let len = u32::try_from(action.len()).unwrap().to_le_bytes();

    [&len[..], action].concat().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The registry checks every guard call of a step, whatever scope its counter is under. A step that
/// states nothing cannot schedule in the counter of another scope that governs no part of the bundle.
#[test]
fn an_unstated_step_cannot_schedule_under_another_scope() {
    let (mut one, _) = delayed_send();
    let vault = one.vault();
    let other = one.indexed_scope(0, vault);
    one.cap_sol_for(&other, SOL, &vault).unwrap();
    let counter = counter_address(&other, &vault);
    let empty = one.setup.svm.get_account(&counter).unwrap().data.len();
    let hidden = one.stated_send(3 * TENTH_SOL);
    let inputs = format!(r#"{{"wallet":"{vault}","scope":"{other}"}}"#);

    let message = "check scope {inputs.scope} for {inputs.wallet}";
    let calls = [schedule_call(&action_segment(&hidden))];
    let implementation = registry_calls("test.otherScopeSchedule", "solana.org/test.swapSchedule@^1", message, &calls);
    let plan = one.plan_of(
        "otherRegistry",
        "test.swapSchedule",
        "test.otherScopeSchedule",
        (SWAP_INTERFACE, implementation),
        &inputs,
    );
    let refused = plan.and_then(|plan| one.sign_and_send(&plan)).unwrap_err();
    assert!(refused.is(RegistryError::GuardCallDiffers), "{refused}");

    let documents = hidden_schedule(&one);
    let plan = one.plan_of("hidden", "test.hiddenSchedule", "test.hiddenScheduleGuard", documents, &inputs);
    let refused = plan.and_then(|plan| one.sign_and_send(&plan)).unwrap_err();
    assert!(refused_by_guard(&refused), "{refused}");
    assert_eq!(one.setup.svm.get_account(&counter).unwrap().data.len(), empty);
}

/// The `guard.cancelByVersion` inputs that cancel each schedule of the version accounts of `action`.
fn cancel_by_version_inputs(one: &OneStep, action: &[u8]) -> String {
    let (scope, vault) = (one.own_scope(), one.vault());
    let interface = Address::try_from(&action[..32]).unwrap();
    let implementation = Address::try_from(&action[32..64]).unwrap();

    format!(
        r#"{{"authority":"{vault}","scope":"{scope}","interfaceVersion":"{interface}","implementationVersion":"{implementation}"}}"#
    )
}

/// A cancel only removes a schedule. The registry renders its action with no scope check, so the
/// owner can block the action and still cancel the schedule, which does not come back when the
/// action is allowed again.
#[test]
fn an_action_that_the_scope_blocks_can_still_be_cancelled() {
    let mut one = OneStep::with_rules(&[
        "interface:solana.org/guard.delayAction@^3",
        "interface:solana.org/guard.schedule@^2",
        "interface:solana.org/guard.cancelSchedule@^1",
        "interface:solana.org/token.transfer@^1",
    ]);
    let (scope, vault) = (one.own_scope(), one.vault());
    one.run("delayAction", &delay_inputs(&vault, &scope, "token.transfer", 60)).unwrap();
    one.run("schedule", &schedule_send(&one, TENTH_SOL)).unwrap();
    let allowed = one.remove_scope_entry(&scope, "interface:solana.org/token.transfer@^1");
    one.wait(60);
    let blocked = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(blocked.is(RegistryError::OutOfScope), "{blocked}");

    let text = one.run("cancelSchedule", &cancel_send(&one, TENTH_SOL)).unwrap();
    assert!(text.contains("transfer 0.1 SOL from"), "{text}");
    one.setup.svm.set_account(scope, allowed).unwrap();
    let cancelled = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(cancelled.is(GuardError::Delay), "{cancelled}");
}

/// A pause of the action's implementation does not stop its cancel, so the schedule does not run
/// at once when the pause ends.
#[test]
fn an_action_whose_implementation_is_paused_can_still_be_cancelled() {
    let (mut one, schedule) = delayed_send();
    one.run("schedule", &schedule).unwrap();
    let (pauser, admin) = (crate::svm::pause_authority(), crate::svm::pause_admin());
    let index = one.setup.published.organization.index(DocumentKind::Implementation, "system.token.transfer");
    let pause = crate::client::set_definition_paused(&pauser.pubkey(), &index, true);
    crate::svm::send(&mut one.setup.svm, &[pause], &[&pauser]).unwrap();
    let paused = one.run("schedule", &schedule_send(&one, 2 * TENTH_SOL)).unwrap_err();
    assert!(paused.is(RegistryError::DefinitionPaused), "{paused}");

    one.run("cancelSchedule", &cancel_send(&one, TENTH_SOL)).unwrap();
    let unpause = crate::client::set_definition_paused(&admin.pubkey(), &index, false);
    crate::svm::send(&mut one.setup.svm, &[unpause], &[&admin]).unwrap();
    one.wait(60);
    let cancelled = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(cancelled.is(GuardError::Delay), "{cancelled}");
}

/// When the registry can no longer read an action, its text names the two version accounts, and
/// `guard.cancelByVersion` removes each schedule of them. The action does not run when its
/// documents come back.
#[test]
fn a_schedule_whose_documents_are_gone_is_cancelled_by_its_versions() {
    let (mut one, schedule) = delayed_send();
    one.run("schedule", &schedule).unwrap();
    let action = one.stated_send(TENTH_SOL);
    let implementation = Address::try_from(&action[32..64]).unwrap();
    let document = one.setup.svm.get_account(&implementation).unwrap();
    one.setup.svm.set_account(implementation, solana_account::Account::default()).unwrap();
    assert!(one.run("cancelSchedule", &cancel_send(&one, TENTH_SOL)).is_err());

    let text = one.run("cancelByVersion", &cancel_by_version_inputs(&one, &action)).unwrap();
    assert!(text.contains(&format!("implementation version {implementation}")), "{text}");
    let none = one.run("cancelByVersion", &cancel_by_version_inputs(&one, &action)).unwrap_err();
    assert!(none.is(GuardError::NotScheduled), "{none}");

    one.setup.svm.set_account(implementation, document).unwrap();
    one.wait(60);
    let cancelled = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(cancelled.is(GuardError::Delay), "{cancelled}");
}

/// The counter keeps its entries while the scope names no guard. A cancelled entry is gone, so a
/// guard added again does not bring it back, and an entry that nobody cancelled still counts.
#[test]
fn a_guard_removed_and_added_again_does_not_bring_back_a_cancelled_schedule() {
    let (mut one, schedule) = delayed_send();
    let scope = one.own_scope();
    one.run("schedule", &schedule).unwrap();
    one.run("schedule", &schedule_send(&one, 2 * TENTH_SOL)).unwrap();
    one.run("cancelSchedule", &cancel_send(&one, TENTH_SOL)).unwrap();

    let guards = one.header(&scope).guards;
    one.edit_header(&scope, |header| header.guards = intents_spec::registry::scope::ScopeGuardsV3::NONE);
    one.wait(60);
    one.edit_header(&scope, |header| header.guards = guards);

    let cancelled = one.send_sol(TENTH_SOL).unwrap_err();
    assert!(cancelled.is(GuardError::Delay), "{cancelled}");
    one.send_sol(2 * TENTH_SOL).unwrap();
}

/// A delay or a cooldown on an action that only cancels or tightens would let a thief with the owner's
/// key slow the owner's defence, such as the cancel of a scheduled drain. The guard refuses it.
#[test]
fn a_delay_on_a_defence_action_is_refused() {
    let mut one = OneStep::new();
    let (scope, vault) = (one.own_scope(), one.vault());
    let defences =
        ["guard.cancelSchedule", "guard.cancelByVersion", "scope.cancelChange", "scope.setLock", "labels.remove"];
    for action in defences {
        let refused = one.run("delayAction", &delay_inputs(&vault, &scope, action, 3_600)).unwrap_err();
        assert!(refused.is(GuardError::TimedDefence), "{action}: {refused}");
    }

    let next_major =
        delay_inputs(&vault, &scope, "scope.story.freeze", 3_600).replace(r#""major":"1""#, r#""major":"2""#);
    let refused = one.run("delayAction", &next_major).unwrap_err();
    assert!(refused.is(GuardError::TimedDefence), "{refused}");

    one.run("delayAction", &delay_inputs(&vault, &scope, "token.transfer", 3_600)).unwrap();
}

/// What the signed text of a schedule and of a cancel cost, with one schedule waiting for the cancel.
pub(crate) struct ScheduleCosts {
    pub(crate) schedule: Cost,
    pub(crate) cancel: Cost,
}

pub(crate) fn pinned_costs() -> Result<ScheduleCosts, Failure> {
    let (mut one, schedule) = delayed_send();
    let schedule_cost = one.cost_of("schedule", &schedule)?;
    one.run("schedule", &schedule)?;
    let cancel = one.cost_of("cancelSchedule", &cancel_send(&one, TENTH_SOL))?;

    Ok(ScheduleCosts { schedule: schedule_cost, cancel })
}

const MEMO_TRANSFER: &str =
    include_str!("../../../../../../definitions/solana.org/compiled/implementations/system/token/transfer/memo.json");

/// The `guard.schedule` inputs and the stated action of a SOL send of a tenth of a SOL with `memo`.
fn memo_send(one: &OneStep, memo: &str) -> (String, Vec<u8>) {
    let (vault, recipient, mint) = (one.vault(), one.setup.recipient, Address::default());
    let inputs =
        format!(r#"{{"from":"{vault}","to":"{recipient}","mint":"{mint}","amount":"{TENTH_SOL}","memo":"{memo}"}}"#);
    let action = format!(
        r#"{{"interface":"solana.org/token.transfer@^1","implementation":"solana.org/system.token.transfer.memo@^1","inputs":{inputs}}}"#
    );
    let request = intent_text("token.transfer", "system.token.transfer.memo", &inputs);
    let mut compiled = catalog(&one.setup.published.organization);
    compiled.compile_interface(definitions::TOKEN_TRANSFER).unwrap();
    compiled.compile_implementation(MEMO_TRANSFER).unwrap();
    let intent = compiled.compile_intent(&request).unwrap();
    let version = |kind, id: &intents_spec::wire::DocumentIdV1| intents_engine::version_address(kind, id).unwrap();
    let versions = intents_spec::IntentVersions {
        interface: version(
            DocumentKind::Interface,
            intents_spec::Interface::parse(&intent.interface.bytes).unwrap().id(),
        ),
        implementation: version(
            DocumentKind::Implementation,
            intents_spec::Implementation::parse(&intent.implementation.bytes).unwrap().id(),
        ),
    };

    (action, intents_spec::Versioned { versions, bytes: &intent.bytes }.to_vec())
}

/// A stored action whose memo reads as an own label, as a schedule from before the refusal holds it.
/// `guard.cancelSchedule` prints the action in a nested text, so the planner, the verifier and the
/// registry refuse it.
/// `guard.cancelByVersion` prints no action, so it still cancels the schedule.
#[test]
fn a_stored_action_whose_memo_reads_as_an_own_label_is_cancelled_by_its_versions() {
    let (mut one, _) = delayed_send();
    one.publish_extra("token.transfer", "system.token.transfer.memo", (definitions::TOKEN_TRANSFER, MEMO_TRANSFER))
        .unwrap();
    let (scope, vault) = (one.own_scope(), one.vault());
    let (stated, _) = memo_send(&one, "my vaulx");
    one.run("schedule", &format!(r#"{{"wallet":"{vault}","scope":"{scope}","action":{stated}}}"#)).unwrap();

    let cancel = |stated: &str| format!(r#"{{"authority":"{vault}","scope":"{scope}","action":{stated}}}"#);
    let plan = one.plan("cancelSchedule", &cancel(&stated)).unwrap();

    let counter = counter_address(&scope, &vault);
    let mut account = one.setup.svm.get_account(&counter).unwrap();
    let at = account.data.windows(8).position(|window| window == b"my vaulx").unwrap();
    account.data[at..at + 8].copy_from_slice(b"my vault");
    one.setup.svm.set_account(counter, account).unwrap();

    let (own, action) = memo_send(&one, "my vault");
    let refused = one.plan("cancelSchedule", &cancel(&own)).unwrap_err();
    assert!(refused.to_string().contains("OwnLabelText"), "{refused}");

    let mut tampered = plan.clone();
    for instruction in &mut tampered.transaction.instructions {
        instruction.data = replaced(&instruction.data, b"my vaulx", b"my vault");
    }
    let verified = intents_program_testing::verify(&one.setup.svm, &tampered.transaction).unwrap_err();
    assert!(format!("{verified:?}").contains("OwnLabelText"), "{verified:?}");
    let rendered = one.sign_and_send(&tampered).unwrap_err();
    assert!(rendered.is(RegistryError::BadMessage), "{rendered}");
    assert!(format!("{rendered:?}").contains("OwnLabelText"), "{rendered:?}");

    one.run("cancelByVersion", &cancel_by_version_inputs(&one, &action)).unwrap();
    let none = one.run("cancelByVersion", &cancel_by_version_inputs(&one, &action)).unwrap_err();
    assert!(none.is(GuardError::NotScheduled), "{none}");
}

/// `bytes` with each `from` replaced by `to`, of the same length.
fn replaced(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    while let Some(at) = out.windows(from.len()).position(|window| window == from) {
        out[at..at + from.len()].copy_from_slice(to);
    }

    out
}
