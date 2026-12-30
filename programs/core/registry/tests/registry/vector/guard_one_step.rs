//! Each guard rule action is one step: it sets its rule, creates the config and the signer's counter
//! where they are missing, and adds the scope guard to the scope where the scope does not name it.
//! The wallet's next text then runs through the guard's hooks.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "the helpers panic like the tests that call them"
)]

use anchor_lang::InstructionData;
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

const GUARD_SO: &[u8] = include_bytes!("../../../../../target/deploy/scope_guard.so");
const SOL_MINT: &str = "11111111111111111111111111111111";
const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const MAX_TEXT_LEN: usize = 1_024;
const TENTH_SOL: u64 = 100_000_000;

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
        _ => None,
    }
}

/// A wallet that sends SOL with `system.token.transfer` and signs the guard actions.
struct OneStep {
    setup: Setup,
    published: Vec<&'static str>,
    /// The compute units of the last text that `run` sent.
    units: u64,
}

impl OneStep {
    fn new() -> Self {
        let mut setup = Setup::for_definition(definitions::TOKEN_TRANSFER, definitions::SYSTEM_TRANSFER).unwrap();
        setup.svm.add_program(scope_guard::ID, GUARD_SO).unwrap();
        setup.svm.airdrop(&setup.wallet.system_address(), 5 * SOL).unwrap();

        Self { setup, published: Vec::new(), units: 0 }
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
        let (interface, implementation) =
            guard_documents(action).ok_or_else(|| failure(format!("no guard action {action}")))?;
        let name = format!("guard.{action}");
        let mut compiled = catalog(&self.setup.published.organization);
        let interface_doc = compiled.compile_interface(interface).map_err(compile_error)?.bytes.clone();
        let implementation_doc = compiled.compile_implementation(implementation).map_err(compile_error)?.bytes.clone();
        if !self.published.contains(&action) {
            self.publish(&name, &interface_doc, &implementation_doc)?;
            self.published.push(action);
        }

        let slot = self.setup.svm.get_sysvar::<solana_clock::Clock>().slot;
        self.setup.svm.warp_to_slot(slot + 1);
        let request = intent_text(&name, &format!("intents.{name}"), inputs);
        let compiled = compiled.compile_intent(&request).map_err(compile_error)?;
        let documents = Documents::from_compiled(compiled, &self.setup.payer.pubkey());
        let plan = self.setup.planned(&[&documents], None)?;
        let statement = self.setup.prepare(&plan, None)?;
        let text = statement.text.clone();
        let signature = self.setup.owner.sign_message(text.as_bytes());
        let transaction = statement.instructions(signature.as_ref(), None)?;
        self.units = send(&mut self.setup.svm, &transaction, &[&self.setup.payer])?.compute_units_consumed;

        Ok(text)
    }

    fn publish(&mut self, name: &str, interface: &[u8], implementation: &[u8]) -> Result<(), Failure> {
        let setup = &mut self.setup;
        let organization = &setup.published.organization;
        let interface_index = organization.index(DocumentKind::Interface, name);
        let implementation_index = organization.index(DocumentKind::Implementation, &format!("intents.{name}"));
        organization.publish_head(&mut setup.svm, name, interface)?;
        organization.publish(&mut setup.svm, &format!("intents.{name}"), implementation, Some(interface_index))?;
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

    fn exists(&self, address: &Address) -> bool {
        self.setup.svm.get_account(address).is_some_and(|account| account.lamports > 0)
    }

    /// The guards that `scope` names.
    fn guards(&self, scope: &Address) -> Vec<GuardTarget> {
        self.header(scope).guards().unwrap().to_vec()
    }

    /// A scope that the payer creates, with `authority` and the entry `org:solana.org`.
    fn indexed_scope(&mut self, index: u16, authority: Address) -> Address {
        let creator = self.setup.payer.pubkey();
        let scope =
            Address::find_program_address(&[SCOPE_SEED, creator.as_ref(), &index.to_le_bytes()], &registry::ID).0;
        let args = CreateScopeArgs {
            index,
            authority,
            lock: u8::from(ScopeLock::Editable),
            maximum_age: 300,
            entries: vec![entry("org:solana.org", vec![])],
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

    assert!(text.contains(&format!("turn the guard on for {vault} if it is off")), "{text}");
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
        [("guard.schedule", GuardError::DelayedSchedule), ("scope.removeGuard", GuardError::DelayedGuardRemoval)]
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

/// The signed text states the rent of the config and the counter in its `Rent:` line. A span that
/// costs more rent than the signed cap allows fails, and creates nothing.
#[test]
fn a_step_whose_rent_passes_the_signed_cap_fails() {
    let mut one = OneStep::new();
    let (scope, vault) = (one.own_scope(), one.vault());
    let (interface, implementation) = guard_documents("limitOutflow").unwrap();
    let mut compiled = catalog(&one.setup.published.organization);
    let interface_doc = compiled.compile_interface(interface).map_err(compile_error).unwrap().bytes.clone();
    let implementation_doc =
        compiled.compile_implementation(implementation).map_err(compile_error).unwrap().bytes.clone();
    one.publish("guard.limitOutflow", &interface_doc, &implementation_doc).unwrap();

    let inputs = format!(
        r#"{{"authority":"{vault}","scope":"{scope}","mint":"{SOL_MINT}","amount":"{SOL}","windowSeconds":"60","maxRent":"0"}}"#
    );
    let request = intent_text("guard.limitOutflow", "intents.guard.limitOutflow", &inputs);
    let documents = Documents::from_compiled(
        compiled.compile_intent(&request).map_err(compile_error).unwrap(),
        &one.setup.payer.pubkey(),
    );
    let plan = one.setup.planned(&[&documents], None).unwrap();
    let text = one.setup.prepare(&plan, None).unwrap().text;
    assert!(text.contains("\n\nRent: up to 0.0") && text.contains(&format!("SOL from {vault}\n")), "{text}");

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
    assert!(text.contains(&format!("turn the guard on for {vault} if it is off")), "{text}");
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
