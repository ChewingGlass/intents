use bytemuck::{bytes_of, Zeroable};
use intents_guards::{guarded_addresses, Meta};
use intents_spec::wire::{PodU32, PodU64};
use intents_spec::{AccountRole, Address as SpecAddress, Intent};
use registry::instruction as ix;
use scope_guard::state::{config_address, counter_address, ConfigV1, MintRule, TimingRule, VERSION};

use super::host::{relay_call, relay_transaction, send_decoded};
use super::scope::{entry, install, Scopes};
use super::*;

mod compute;
mod schedule;
mod token2022;

pub(super) fn metas([program, config, counter, wallet]: [Address; 4]) -> [AccountMeta; 4] {
    [
        AccountMeta::new_readonly(program, false),
        AccountMeta::new_readonly(config, false),
        AccountMeta::new(counter, false),
        AccountMeta::new_readonly(wallet, false),
    ]
}

pub(super) fn append_end_accounts(
    end: &mut Instruction,
    span: &[intents_planner::Instruction],
    raised: &[SpecAddress],
    guard: [Address; 4],
    scope: Address,
) -> Result<(), Failure> {
    let payer = end.accounts.first().ok_or_else(|| failure("missing payer".into()))?.pubkey;
    let [_, _, _, wallet] = guard;
    let named = span.iter().flat_map(|ix| &ix.accounts).map(|meta| {
        let role = if raised.contains(&meta.address) && meta.address != spec_address(&payer) {
            meta.role.union(AccountRole::Writable)
        } else {
            meta.role
        };

        Meta { address: meta.address, role }
    });
    let tracked = guarded_addresses(named, &spec_address(&payer))
        .into_iter()
        .filter(|address| address.0 != payer.to_bytes() && address.0 != wallet.to_bytes())
        .map(|address| AccountMeta::new_readonly(Address::new_from_array(address.0), false));

    end.accounts.extend(metas(guard).into_iter().chain([AccountMeta::new_readonly(scope, false)]).chain(tracked));

    Ok(())
}

pub(crate) struct Guarded {
    pub(crate) setup: Setup,
    pub(crate) scope: Scopes,
    config: ConfigV1,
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

    /// Adds the guard program, a scope that admits `chewing.glass`, and the guarded wallet to `setup`.
    pub(crate) fn around(mut setup: Setup) -> Result<Self, Failure> {
        let binary = include_bytes!("../../../../../target/deploy/scope_guard.so");
        setup.svm.add_program(scope_guard::ID, binary).map_err(|error| failure(format!("{error:?}")))?;
        let scope = Scopes::new();
        scope.create(&mut setup, vec![entry("org:chewing.glass", vec![])], 300)?;
        install(&mut setup, guarded_owner(), scope.key)?;
        let config = ConfigV1 { version: VERSION, scope: spec_address(&scope.key), ..ConfigV1::zeroed() };

        Ok(Self { setup, scope, config })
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
            scope_guard::REGISTER,
        );
        send(&mut self.setup.svm, &[register], &[&self.scope.admin])?;

        let guard = Some(registry::ScopeGuardArgs { program: scope_guard::ID, config });
        self.scope.change(&mut self.setup, ix::ScopeSetGuard { guard }, &self.scope.admin)?;
        self.setup.guard = Some([scope_guard::ID, config, counter, wallet]);

        Ok(())
    }

    /// Creates or replaces the guard's config of the scope.
    fn configure(&mut self, rules: &[MintRule], timings: &[TimingRule]) -> Result<TransactionMetadata, Failure> {
        self.config.mint_count = u8::try_from(rules.len()).map_err(|error| failure(error.to_string()))?;
        self.config.timing_count = u8::try_from(timings.len()).map_err(|error| failure(error.to_string()))?;
        self.config.mints = [MintRule::zeroed(); scope_guard::state::MAX_MINTS];
        self.config.timings = [TimingRule::zeroed(); scope_guard::state::MAX_TIMINGS];
        self.config.mints.iter_mut().zip(rules).for_each(|(at, rule)| *at = *rule);
        self.config.timings.iter_mut().zip(timings).for_each(|(at, timing)| *at = *timing);

        let configure = guard_ix(
            [
                AccountMeta::new(self.scope.admin.pubkey(), true),
                AccountMeta::new_readonly(self.scope.key, false),
                AccountMeta::new(config_address(&self.scope.key), false),
                AccountMeta::new_readonly(Address::default(), false),
            ],
            &[scope_guard::CONFIGURE.as_slice(), bytes_of(&self.config)].concat(),
        );

        send(&mut self.setup.svm, &[configure], &[&self.scope.admin])
    }

    fn send_sol(&mut self, lamports: u64, fee: Option<NonZeroU64>) -> Result<TransactionMetadata, Failure> {
        let system = self.setup.wallet.system_address();
        let plan = self.setup.plan("system.token.transfer", system, Address::default(), lamports)?;
        let statement = self.setup.prepare_with_relay(&plan, None, fee)?;
        let signature = self.setup.owner.sign_message(statement.text.as_bytes());
        let signed = statement.instructions(signature.as_ref(), None)?;

        send(&mut self.setup.svm, &signed, &[&self.setup.payer])
    }

    fn send_sol_flow(&mut self, lamports: &[u64], fee: Option<NonZeroU64>) -> Result<TransactionMetadata, Failure> {
        let system = self.setup.wallet.system_address();
        let plans = lamports
            .iter()
            .map(|amount| self.setup.plan("system.token.transfer", system, Address::default(), *amount))
            .collect::<Result<Vec<_>, _>>()?;
        let call = relay_call(&self.setup, &plans, fee)?;
        let transaction = relay_transaction(&self.setup, &call, 0, |_| {})?;

        send_decoded(&mut self.setup, &transaction)
    }

    fn advance_seconds(&mut self, seconds: i64) {
        let mut clock = self.setup.svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp = clock.unix_timestamp.saturating_add(seconds);
        self.setup.svm.set_sysvar(&clock);
    }
}

fn guard_ix<const N: usize>(accounts: [AccountMeta; N], data: &[u8]) -> Instruction {
    Instruction { program_id: scope_guard::ID, accounts: accounts.into(), data: data.to_vec() }
}

pub(crate) fn cap(mint: Address, amount: u64) -> MintRule {
    MintRule {
        mint: spec_address(&mint),
        window_seconds: PodU32::new(20),
        mode: MintRule::AMOUNT,
        reserved: [0; 3],
        limit: PodU64::new(amount),
    }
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

/// `GuardAfter` has no caller check. Outside the `end_intent` of a guarded span, it finds the
/// counter inactive and fails.
#[test]
fn guard_after_outside_end_intent_fails() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    guarded.send_sol(100_000_000, None).unwrap();

    let [_, config, counter, wallet] = guarded.setup.guard.unwrap();
    let after = guard_ix(
        [
            AccountMeta::new_readonly(guarded.scope.key, false),
            AccountMeta::new_readonly(guarded.scope.key, false),
            AccountMeta::new_readonly(config, false),
            AccountMeta::new(counter, false),
            AccountMeta::new_readonly(wallet, false),
        ],
        &intents_spec::registry::scope::GUARD_AFTER,
    );
    let failed = send(&mut guarded.setup.svm, &[after], &[&guarded.setup.payer]).unwrap_err();
    assert!(failed.error.contains("UninitializedAccount"), "{failed}");
}

#[test]
fn a_loosening_delay_lets_the_guard_config_only_narrow() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let delay = ix::ScopeSetLoosenDelay { hours: 24 };
    guarded.scope.change(&mut guarded.setup, delay, &guarded.scope.admin).unwrap();

    let wider = guarded.configure(&[cap(Address::default(), 2 * SOL)], &[]).unwrap_err();
    assert!(wider.error.contains("Immutable"), "{wider}");
    guarded.configure(&[cap(Address::default(), 500_000_000)], &[]).unwrap();
}

#[test]
fn a_declared_outflow_after_the_span_counts_against_the_breaker() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let error = guarded.send_sol(SOL, NonZeroU64::new(1)).unwrap_err();
    assert!(error.is(scope_guard::GuardError::SpendLimit), "{error}");
    assert_eq!(lamports(&guarded.setup.svm, &guarded.setup.wallet.system_address()), 5 * SOL);
    guarded.send_sol(SOL, None).unwrap();
}

#[test]
fn a_declared_outflow_after_the_last_flow_step_counts_against_the_breaker() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let error = guarded.send_sol_flow(&[500_000_000, 500_000_000], NonZeroU64::new(1)).unwrap_err();
    assert!(error.is(scope_guard::GuardError::SpendLimit), "{error}");
    assert_eq!(lamports(&guarded.setup.svm, &guarded.setup.wallet.system_address()), 5 * SOL);
    guarded.send_sol_flow(&[500_000_000, 500_000_000], None).unwrap();
}

/// The guard limits only what it measures. The wallet's outflow counts, and the account of an unknown
/// kind that receives it counts nothing.
#[test]
fn a_span_that_writes_an_account_of_an_unknown_kind_passes_uncounted() {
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
    let system = guarded.setup.wallet.system_address();
    let plan = guarded.setup.plan("system.token.transfer", system, Address::default(), SOL).unwrap();
    let planned = plan.intents.first().unwrap();
    let intent = Intent::parse(&planned.intent).unwrap();
    let timing = TimingRule {
        interface: scope_guard::interface_key(intent.interface()),
        delay: PodU32::new(0),
        cooldown: PodU32::new(12),
    };
    guarded.set_rules(&[cap(Address::default(), 3 * SOL)], &[timing]).unwrap();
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
fn the_delay_uses_a_scheduled_intent_digest_once() {
    let mut guarded = Guarded::new(definitions::SYSTEM_TRANSFER).unwrap();
    let wallet = guarded.setup.wallet.system_address();
    let plan = guarded.setup.plan("system.token.transfer", wallet, Address::default(), SOL).unwrap();
    let planned = plan.intents.first().unwrap();
    let intent = Intent::parse(&planned.intent).unwrap();
    let timing = TimingRule {
        interface: scope_guard::interface_key(intent.interface()),
        delay: PodU32::new(10),
        cooldown: PodU32::new(0),
    };
    let digest = Address::new_from_array(solana_sha256_hasher::hash(&planned.intent).to_bytes());
    guarded.set_rules(&[cap(Address::default(), 3 * SOL)], &[timing]).unwrap();
    let missing = guarded.send_sol(SOL, None).unwrap_err();
    assert!(missing.is(scope_guard::GuardError::Delay), "{missing}");

    schedule(&mut guarded, digest).unwrap();
    let early = guarded.send_sol(SOL, None).unwrap_err();
    assert!(early.is(scope_guard::GuardError::Delay), "{early}");

    guarded.advance_seconds(10);
    guarded.send_sol(SOL, None).unwrap();
    let replay = guarded.send_sol(SOL, None).unwrap_err();
    assert!(replay.is(scope_guard::GuardError::Delay), "{replay}");
}

fn schedule(guarded: &mut Guarded, digest: Address) -> Result<TransactionMetadata, Failure> {
    use crate::fixture::DocumentTarget;
    use crate::intents::{catalog, intent_text, report as compile_error};
    use intents_program_testing::Documents;
    use intents_spec::wire::DocumentKind;

    let setup = &mut guarded.setup;
    let organization = &setup.published.organization;
    let mut compiled = catalog(organization);
    let interface = include_str!("../../../../../../definitions/chewing.glass/interfaces/guard/schedule.json");
    let implementation =
        include_str!("../../../../../../definitions/chewing.glass/implementations/intents/guard/schedule.json");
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
    let inputs = format!(r#"{{"wallet":"{wallet}","scope":"{scope}","digest":"{digest}"}}"#);
    let request = intent_text("guard.schedule", "intents.guard.schedule", &inputs);
    let compiled = compiled.compile_intent(&request).map_err(compile_error)?;
    let documents = Documents::from_compiled(compiled, &setup.payer.pubkey());
    let plan = prepare(&setup.svm, &documents).map_err(|error| failure(format!("{error:?}")))?;
    let transaction = setup.signed(&plan, None)?;

    send(&mut setup.svm, &transaction, &[&setup.payer])
}

#[test]
fn assign_counts_the_system_wallets_entire_balance_even_without_intent_assertions() {
    let interface = include_str!("guard/assign-interface.json");
    let implementation = include_str!("guard/assign-system.json");
    let mut guarded = Guarded::for_definition(interface, implementation).unwrap();
    guarded.set_rules(&[cap(Address::default(), SOL)], &[]).unwrap();
    let setup = &mut guarded.setup;
    let wallet = setup.wallet.system_address();
    let program = registry::ID;
    let request = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"chewing.glass/test.assign@^1",
            "implementation":"chewing.glass/test.systemAssign@^1","options":{{"assertions":false}},
            "inputs":{{"wallet":"{wallet}","program":"{program}"}}}}"#
    );
    let documents = setup.published.compile(&request, &setup.payer.pubkey()).unwrap();
    let plan = prepare(&setup.svm, &documents).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    let error = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
    assert!(error.is(scope_guard::GuardError::SpendLimit), "{error}");
    let wallet = setup.svm.get_account(&wallet).unwrap();
    assert_eq!(wallet.owner, Address::default());
    assert_eq!(wallet.lamports, 5 * SOL);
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
        let plan = super::rent::add_label(&self.setup, &Address::new_unique(), "Bob", None)?;
        let transaction = self.setup.signed(&plan, None)?;

        send(&mut self.setup.svm, &transaction, &[&self.setup.payer])
    }
}

#[test]
fn the_breaker_counts_the_rent_that_the_system_wallet_pays() {
    let rent = label_rent().unwrap();

    let mut short = Guarded::for_definition(super::rent::LABELS_ADD_INTERFACE, super::rent::LABELS_ADD).unwrap();
    short.set_rules(&[cap(Address::default(), rent - 1)], &[]).unwrap();
    let error = short.add_label().unwrap_err();
    assert!(error.is(scope_guard::GuardError::SpendLimit), "{error}");

    let mut exact = Guarded::for_definition(super::rent::LABELS_ADD_INTERFACE, super::rent::LABELS_ADD).unwrap();
    exact.set_rules(&[cap(Address::default(), rent)], &[]).unwrap();
    exact.add_label().unwrap();
}
