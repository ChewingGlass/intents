use intents_spec::wire::{PodU32, PodU64, Reserved};
use intents_spec::Interface;
use registry::ScopeUpdate;
use scope_guard::instructions::ConfigureArgs;
use scope_guard::state::{config_address, counter_address, MintRule, TimingRule};
use scope_guard::{MintMode, Unlisted};

use super::scope::{entry, install, Scopes};
use super::*;
use crate::cost::Cost;
use crate::guard_hooks::stated_action;

mod in_force;
mod schedule;
mod token2022;

pub(crate) struct Guarded {
    pub(crate) setup: Setup,
    pub(crate) scope: Scopes,
}

/// The key of the wallet that a guarded fixture installs under its scope.
pub(crate) fn guarded_owner() -> Keypair {
    Keypair::new_from_array([0x95; 32])
}

impl Guarded {
    fn new(implementation: &'static str) -> Result<Self, Failure> {
        Self::for_definition(definitions::TOKEN_TRANSFER, implementation)
    }

    fn for_definition(interface: &'static str, implementation: &'static str) -> Result<Self, Failure> {
        Self::around(Setup::for_definition(interface, implementation)?)
    }

    /// Adds the guard program, a scope that admits `solana.org`, and the guarded wallet to `setup`.
    pub(crate) fn around(mut setup: Setup) -> Result<Self, Failure> {
        let binary = include_bytes!("../../../../../target/deploy/scope_guard.so");
        setup.svm.add_program(scope_guard::ID, binary).map_err(|error| failure(format!("{error:?}")))?;
        let scope = Scopes::new();
        scope.create(&mut setup, vec![entry("org:solana.org", vec![])], 300)?;
        install(&mut setup, guarded_owner(), scope.key)?;

        Ok(Self { setup, scope })
    }

    pub(crate) fn set_rules(&mut self, rules: &[MintRule], timings: &[TimingRule]) -> Result<(), Failure> {
        self.configure(rules, timings)?;

        let config = config_address(&self.scope.key);
        let wallet = self.setup.wallet.system_address();
        let counter = counter_address(&self.scope.key, &wallet);
        let register = guard_ix(
            [
                AccountMeta::new(self.scope.admin.pubkey(), true),
                AccountMeta::new_readonly(self.scope.key, false),
                AccountMeta::new_readonly(config, false),
                AccountMeta::new_readonly(wallet, false),
                AccountMeta::new(counter, false),
                AccountMeta::new_readonly(Address::default(), false),
            ],
            &anchor_lang::InstructionData::data(&scope_guard::instruction::Register {}),
        );
        send(&mut self.setup.svm, &[register], &[&self.scope.admin])?;

        let guard = registry::ScopeGuardArgs { program: scope_guard::ID, config };
        self.scope.change(&mut self.setup, ScopeUpdate::AddGuard(guard), &self.scope.admin)?;

        Ok(())
    }

    /// Creates or replaces the guard's config of the scope. Each unlisted mint may lose nothing, so a
    /// rule set without SOL gets one of 100 SOL, which pays the fees.
    fn configure(&mut self, rules: &[MintRule], timings: &[TimingRule]) -> Result<TransactionMetadata, Failure> {
        let sol = intents_spec::Address::default();
        let added = (!rules.iter().any(|rule| rule.mint == sol)).then(|| cap(Address::default(), 100 * SOL));
        let mints: Vec<MintRule> = rules.iter().chain(&added).copied().collect();
        let args = ConfigureArgs::of(Unlisted::Refuse, &mints, timings);

        let configure = guard_ix(
            [
                AccountMeta::new(self.scope.admin.pubkey(), true),
                AccountMeta::new_readonly(self.scope.key, false),
                AccountMeta::new(config_address(&self.scope.key), false),
                AccountMeta::new_readonly(Address::default(), false),
            ],
            &anchor_lang::InstructionData::data(&scope_guard::instruction::Configure { args }),
        );

        send(&mut self.setup.svm, &[configure], &[&self.scope.admin])
    }

    /// Sends `lamports` from the system wallet, with `fee` to the fee payer after the step.
    fn send_sol(&mut self, lamports: u64, fee: Option<NonZeroU64>) -> Result<TransactionMetadata, Failure> {
        self.send_sol_bundle(&[lamports], fee)
    }

    /// One `execute` of a SOL send of each of `lamports`, with `fee` to the fee payer after the steps.
    fn send_sol_bundle(&mut self, lamports: &[u64], fee: Option<NonZeroU64>) -> Result<TransactionMetadata, Failure> {
        let plan = self.sol_bundle(lamports, fee)?;
        let setup = &mut self.setup;
        let signed = setup.signed(&plan, None)?;

        send(&mut setup.svm, &signed, &[&setup.payer])
    }

    /// The plan of the steps that [`Self::send_sol_bundle`] sends.
    fn sol_bundle(&self, lamports: &[u64], fee: Option<NonZeroU64>) -> Result<Plan, Failure> {
        let setup = &self.setup;
        let system = setup.wallet.system_address();
        let documents = lamports
            .iter()
            .map(|amount| {
                let text = setup.intent("system.token.transfer", system, Address::default(), *amount);
                setup.published.compile(&text, &setup.payer.pubkey())
            })
            .collect::<Result<Vec<_>, _>>()?;

        setup.planned(&documents.iter().collect::<Vec<_>>(), fee)
    }

    fn advance_seconds(&mut self, seconds: i64) {
        let mut clock = self.setup.svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp = clock.unix_timestamp.saturating_add(seconds);
        self.setup.svm.set_sysvar(&clock);
    }

    /// The interface of a SOL send, which a timing rule names.
    fn send_interface(&self) -> Result<Vec<u8>, Failure> {
        let system = self.setup.wallet.system_address();
        let text = self.setup.intent("system.token.transfer", system, Address::default(), SOL);

        Ok(self.setup.published.compile(&text, &self.setup.payer.pubkey())?.interface)
    }

    /// A send of `lamports` as the `action` input of `guard.schedule` takes it.
    fn send_action(&self, lamports: u64) -> String {
        let system = self.setup.wallet.system_address();
        let text = self.setup.intent("system.token.transfer", system, Address::default(), lamports);
        let mut action: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        if let Some(fields) = action.as_object_mut() {
            fields.remove("spec");
            fields.remove("kind");
        }

        action.to_string()
    }

    /// The action that the guard stores for a schedule of a send of `lamports`.
    fn stated_send(&self, lamports: u64) -> Result<Vec<u8>, Failure> {
        let system = self.setup.wallet.system_address();
        let text = self.setup.intent("system.token.transfer", system, Address::default(), lamports);
        let documents = self.setup.published.compile(&text, &self.setup.payer.pubkey())?;

        Ok(stated_action(&documents.intent, &documents))
    }
}

/// The timing rule of `interface`, a document.
fn timing(interface: &[u8], delay: u32, cooldown: u32) -> Result<TimingRule, Failure> {
    let interface = Interface::parse(interface).map_err(|error| failure(format!("{error:?}")))?;

    Ok(TimingRule {
        delay: PodU32::new(delay),
        cooldown: PodU32::new(cooldown),
        ..TimingRule::none(scope_guard::interface_key(interface.id()))
    })
}

fn guard_ix<const N: usize>(accounts: [AccountMeta; N], data: &[u8]) -> Instruction {
    Instruction { program_id: scope_guard::ID, accounts: accounts.into(), data: data.to_vec() }
}

pub(crate) fn cap(mint: Address, amount: u64) -> MintRule {
    MintRule {
        mint: spec_address(&mint),
        window_seconds: PodU32::new(20),
        mode: MintMode::Amount.into(),
        reserved: Reserved::ZERO,
        limit: PodU64::new(amount),
    }
}

#[test]
fn a_loosening_delay_lets_the_guard_config_only_narrow() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let delay = ScopeUpdate::SetLoosenDelay(24);
    guarded.scope.change(&mut guarded.setup, delay, &guarded.scope.admin).unwrap();

    let wider = guarded.configure(&[cap(Address::default(), 2 * SOL)], &[]).unwrap_err();
    assert!(wider.is(scope_guard::GuardError::ScopeLocked), "{wider}");
    guarded.configure(&[cap(Address::default(), 500_000_000)], &[]).unwrap();
}

#[test]
fn the_breaker_refuses_a_second_send_until_the_window_decays() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    guarded.send_sol(800_000_000, None).unwrap();

    let error = guarded.send_sol(800_000_000, None).unwrap_err();
    assert!(error.is(scope_guard::GuardError::SpendLimit), "{error}");
    guarded.advance_seconds(20);
    guarded.send_sol(800_000_000, None).unwrap();
}

/// `execute` pays the relay fee after the hooks, and the guard counts the fee that the claim
/// declares.
#[test]
fn a_declared_relay_fee_counts_against_the_breaker() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let error = guarded.send_sol(SOL, NonZeroU64::new(1)).unwrap_err();
    assert!(error.is(scope_guard::GuardError::SpendLimit), "{error}");
    assert_eq!(lamports(&guarded.setup.svm, &guarded.setup.wallet.system_address()), 5 * SOL);
    guarded.send_sol(SOL, None).unwrap();
}

/// The guard counts the steps of one `execute` together, with its relay fee.
#[test]
fn a_declared_relay_fee_after_the_last_step_counts_against_the_breaker() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let error = guarded.send_sol_bundle(&[500_000_000, 500_000_000], NonZeroU64::new(1)).unwrap_err();
    assert!(error.is(scope_guard::GuardError::SpendLimit), "{error}");
    assert_eq!(lamports(&guarded.setup.svm, &guarded.setup.wallet.system_address()), 5 * SOL);
    guarded.send_sol_bundle(&[500_000_000, 500_000_000], None).unwrap();
}

/// The guard limits only what it measures. The wallet's outflow counts, and the account of an unknown
/// kind that receives it counts nothing.
#[test]
fn a_bundle_that_writes_an_account_of_an_unknown_kind_passes_uncounted() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let recipient = guarded.setup.recipient;
    let pool = solana_account::Account {
        lamports: SOL,
        data: vec![1, 2, 3],
        owner: Address::new_from_array([0x55; 32]),
        executable: false,
        rent_epoch: 0,
    };
    guarded.setup.svm.set_account(recipient, pool).unwrap();

    guarded.send_sol(600_000_000, None).unwrap();
    assert_eq!(lamports(&guarded.setup.svm, &recipient), SOL + 600_000_000);
    let error = guarded.send_sol(600_000_000, None).unwrap_err();
    assert!(error.is(scope_guard::GuardError::SpendLimit), "{error}");
}

#[test]
fn an_interface_cannot_run_again_inside_its_cooldown() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let interface = guarded.send_interface().unwrap();
    guarded.set_rules(&[cap(Address::default(), 3 * SOL)], &[timing(&interface, 0, 12).unwrap()]).unwrap();
    guarded.send_sol(SOL, None).unwrap();

    let error = guarded.send_sol(SOL, None).unwrap_err();
    assert!(error.is(scope_guard::GuardError::Cooldown), "{error}");
    guarded.advance_seconds(12);
    guarded.send_sol(SOL, None).unwrap();
}

#[test]
fn a_guarded_usdc_send_lands() {
    let mut guarded = Guarded::new(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let mint = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
    guarded.set_rules(&[cap(mint, 2_000_000)], &[]).unwrap();
    let setup = &mut guarded.setup;
    let owner = setup.wallet.system_address();
    let recipient = setup.recipient;
    let source = associated_token_account(&owner, &mint);
    let destination = associated_token_account(&recipient, &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &owner, 5_000_000).unwrap();
    set_token_account(&mut setup.svm, &destination, &mint, &recipient, 0).unwrap();
    let plan = setup.plan("splToken.transfer", owner, mint, 1_000_000).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();
    let sent = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    report("Guarded Vector Ed25519 USDC transfer", &setup.payer, &transaction, &sent).unwrap();
    assert_eq!(token_amount(&setup.svm, &source), Some(4_000_000));
}

#[test]
fn a_delayed_send_takes_its_schedule_once() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let action = guarded.send_action(SOL);
    let interface = guarded.send_interface().unwrap();
    guarded.set_rules(&[cap(Address::default(), 3 * SOL)], &[timing(&interface, 10, 0).unwrap()]).unwrap();
    let missing = guarded.send_sol(SOL, None).unwrap_err();
    assert!(missing.is(scope_guard::GuardError::Delay), "{missing}");

    schedule(&mut guarded, &action).unwrap();
    let early = guarded.send_sol(SOL, None).unwrap_err();
    assert!(early.is(scope_guard::GuardError::Delay), "{early}");

    guarded.advance_seconds(10);
    guarded.send_sol(SOL, None).unwrap();
    let replay = guarded.send_sol(SOL, None).unwrap_err();
    assert!(replay.is(scope_guard::GuardError::Delay), "{replay}");
}

fn schedule(guarded: &mut Guarded, action: &str) -> Result<TransactionMetadata, Failure> {
    use crate::fixture::DocumentTarget;
    use crate::intents::{catalog, intent_text, report as compile_error};
    use intents_spec::wire::DocumentKind;

    let setup = &mut guarded.setup;
    let organization = &setup.published.organization;
    let mut compiled = catalog(organization);
    compiled.compile_interface(definitions::TOKEN_TRANSFER).map_err(compile_error)?;
    compiled.compile_implementation(definitions::SYSTEM_TRANSFER).map_err(compile_error)?;
    let interface = include_str!("../../../../../../definitions/solana.org/compiled/interfaces/guard/schedule.json");
    let implementation =
        include_str!("../../../../../../definitions/solana.org/compiled/implementations/intents/guard/schedule.json");
    let interface_doc = compiled.compile_interface(interface).map_err(compile_error)?.bytes.clone();
    let implementation_doc = compiled.compile_implementation(implementation).map_err(compile_error)?.bytes.clone();
    let interface_index = organization.index(DocumentKind::Interface, "guard.schedule");
    let implementation_index = organization.index(DocumentKind::Implementation, "intents.guard.schedule");
    organization.publish_head(&mut setup.svm, "guard.schedule", &interface_doc)?;
    organization.publish(&mut setup.svm, "intents.guard.schedule", &implementation_doc, Some(interface_index))?;
    let version = DocumentTarget::of(&implementation_doc)?.version;
    organization.approve(&mut setup.svm, &organization.approval(&interface_index, &implementation_index), &version)?;

    let wallet = setup.wallet.system_address();
    let scope = guarded.scope.key;
    let inputs = format!(r#"{{"wallet":"{wallet}","scope":"{scope}","action":{action}}}"#);
    let request = intent_text("guard.schedule", "intents.guard.schedule", &inputs);
    let compiled = compiled.compile_intent(&request).map_err(compile_error)?;
    let documents = Documents::from_compiled(compiled, &setup.payer.pubkey());
    let plan = setup.planned(&[&documents], None)?;
    let transaction = setup.signed(&plan, None)?;

    send(&mut setup.svm, &transaction, &[&setup.payer])
}

/// The rent that a first label costs, from a wallet with no breaker rule that the label could meet.
fn label_rent() -> Result<u64, Failure> {
    let mut guarded = Guarded::for_definition(super::rent::LABELS_ADD_INTERFACE, super::rent::LABELS_ADD)?;
    guarded.set_rules(&[cap(Address::default(), 5 * SOL)], &[])?;
    guarded.add_label()?;

    Ok(lamports(&guarded.setup.svm, &super::rent::book_of(&guarded.setup)))
}

impl Guarded {
    fn add_label(&mut self) -> Result<TransactionMetadata, Failure> {
        let plan = super::rent::add_label(&self.setup, &Address::new_unique(), "Bob", None, None)?;
        let transaction = self.setup.signed(&plan, None)?;

        send(&mut self.setup.svm, &transaction, &[&self.setup.payer])
    }
}

#[test]
fn the_breaker_counts_the_rent_that_the_system_wallet_pays() {
    let rent = label_rent().unwrap();

    let mut short = Guarded::for_definition(super::rent::LABELS_ADD_INTERFACE, super::rent::LABELS_ADD).unwrap();
    short.set_rules(&[cap(Address::default(), scope_guard::state::MIN_SOL_CAP_LAMPORTS)], &[]).unwrap();
    short.force_sol_cap(rent - 1).unwrap();
    let error = short.add_label().unwrap_err();
    assert!(error.is(scope_guard::GuardError::SpendLimit), "{error}");

    let mut exact = Guarded::for_definition(super::rent::LABELS_ADD_INTERFACE, super::rent::LABELS_ADD).unwrap();
    exact.set_rules(&[cap(Address::default(), scope_guard::state::MIN_SOL_CAP_LAMPORTS)], &[]).unwrap();
    exact.force_sol_cap(rent).unwrap();
    exact.add_label().unwrap();
}

impl Guarded {
    /// Writes `lamports` as the SOL cap in the stored config. The guard refuses a cap below its floor
    /// in a configure step, so this measures the hook alone. SOL sorts first among the caps.
    fn force_sol_cap(&mut self, lamports: u64) -> Result<(), Failure> {
        let config = config_address(&self.scope.key);
        let mut account = self.setup.svm.get_account(&config).ok_or_else(|| failure("no config".into()))?;
        let document = intents_builder::stored::tail_offset::<scope_guard::state::ConfigV2>();
        let bytes = account.data.get_mut(document..).ok_or_else(|| failure("short config".into()))?;
        let mut stored = intents_spec::wire::DocumentMut::<intents_spec::registry::guard::GuardConfigDoc>::read(bytes)
            .map_err(|error| failure(format!("{error:?}")))?;
        let parts = stored.parts().map_err(|error| failure(format!("{error:?}")))?;
        let sol = parts.mints.first_mut().ok_or_else(|| failure("no SOL cap".into()))?;
        sol.limit = PodU64::new(lamports);

        self.setup.svm.set_account(config, account).map_err(|error| failure(format!("{error:?}")))
    }
}

const HALF_SOL: u64 = 500_000_000;

/// What a guarded send of one step and of two steps cost, under a scope with one guard.
pub(crate) struct GuardedCosts {
    pub(crate) one_step: Cost,
    pub(crate) two_steps: Cost,
}

pub(crate) fn pinned_costs() -> Result<GuardedCosts, Failure> {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER)?;
    guarded.set_rules(&[cap(Address::default(), 3 * SOL)], &[])?;
    let cost_of = |lamports: &[u64]| guarded.setup.cost_of(&guarded.sol_bundle(lamports, None)?);

    Ok(GuardedCosts { one_step: cost_of(&[SOL])?, two_steps: cost_of(&[HALF_SOL, HALF_SOL])? })
}

const HUNDREDTH_SOL: u64 = 10_000_000;

/// What a guarded bundle of `steps` sends of 0.01 SOL costs.
pub(crate) fn guarded_sends_cost(steps: usize) -> Result<Cost, Failure> {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER)?;
    guarded.set_rules(&[cap(Address::default(), 100 * SOL)], &[])?;
    let bundle = guarded.sol_bundle(&vec![HUNDREDTH_SOL; steps], None)?;

    guarded.setup.cost_of(&bundle)
}
