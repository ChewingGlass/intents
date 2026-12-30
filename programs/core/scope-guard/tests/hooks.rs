//! The v3 hooks in LiteSVM. The SVM checks no signatures, so a top-level hook, schedule or cancel
//! names the executor PDA as a signer, as the registry's `invoke_signed` does. A system or token transfer of the
//! principal between the two hooks stands in for the steps of an `execute` call.

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::Address;
use anchor_v2_testing::litesvm::LiteSVM;
use anchor_v2_testing::{Keypair, Message, Signer, VersionedMessage, VersionedTransaction};
use bytemuck::{bytes_of, Zeroable};
use intents_spec::registry::guard_hook::{
    GuardClaimHeadV3, GuardStepV3, EXECUTOR_SEED, GUARD_AFTER_V3, GUARD_BEFORE_V3, GUARD_CLAIM_VERSION,
};
use intents_spec::registry::scope::{
    GuardTarget, ScopeGuardsV3, ScopeHeader, ScopeLock, SCOPE_DISCRIMINATOR, SCOPE_VERSION,
};
use intents_spec::wire::{DocumentIdV1, PodU16, PodU32, PodU64, Reserved};
use intents_spec::Address as SpecAddress;
use scope_guard::instructions::{
    CancelByVersionArgs, ConfigureArgs, InterfaceRef, InterfaceTimingArgs, MintRuleArgs, TimingRuleArgs,
};
use scope_guard::state::{config_address, counter_address, MintRule, TimingRule, EXECUTOR, REGISTRY};
use scope_guard::GuardError;
use scope_guard::{MintMode, Unlisted};

fn mint_args(rule: &MintRule) -> MintRuleArgs {
    MintRuleArgs {
        mint: Address::new_from_array(rule.mint.0),
        window_seconds: rule.window_seconds.get(),
        mode: rule.mode.get().map_or(0, MintMode::code),
        limit: rule.limit.get(),
    }
}

fn timing_args(rule: &TimingRule) -> TimingRuleArgs {
    TimingRuleArgs { interface: rule.interface, delay: rule.delay.get(), cooldown: rule.cooldown.get() }
}

const GUARD: &[u8] = include_bytes!("../../../target/deploy/scope_guard.so");
const SOL: u64 = 1_000_000_000;
const HALF_SOL: u64 = 500_000_000;
const HEADER_LEN: usize = core::mem::size_of::<ScopeHeader>();
const TOKEN_PROGRAM: Address = Address::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const TOKEN_2022_PROGRAM: Address = Address::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const WRAPPED_SOL: Address = Address::from_str_const("So11111111111111111111111111111111111111112");
const TOKEN_RENT: u64 = 2_039_280;
/// The program logs of a transaction that landed.
type Logs = Vec<String>;

const USDC: Address = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");

struct Harness {
    svm: LiteSVM,
    payer: Keypair,
    authority: Keypair,
    principal: Keypair,
    scope: Address,
    recipient: Address,
}

impl Harness {
    fn new(rules: &[MintRule], timings: &[TimingRule]) -> Result<Self, String> {
        let mut svm = LiteSVM::new().with_sigverify(false);
        svm.add_program(scope_guard::ID, GUARD).map_err(debug)?;
        let (payer, authority, principal) = (Keypair::new(), Keypair::new(), Keypair::new());
        for key in [&payer, &authority, &principal] {
            svm.airdrop(&key.pubkey(), 5 * SOL).map_err(|failed| debug(failed.err))?;
        }

        let scope = Address::new_unique();
        let header = ScopeHeader {
            version: SCOPE_VERSION,
            authority: SpecAddress(authority.pubkey().to_bytes()),
            guards: ScopeGuardsV3::NONE,
            ..ScopeHeader::zeroed()
        };
        let data = [SCOPE_DISCRIMINATOR.as_slice(), bytes_of(&header), &[0; 4]].concat();
        svm.set_account(scope, account(REGISTRY, SOL, data)).map_err(debug)?;
        let mut harness = Self { svm, payer, authority, principal, scope, recipient: Address::new_unique() };
        harness.configure(rules, timings)?;
        harness.register()?;

        Ok(harness)
    }

    /// Configures `rules`, which refuse every unlisted mint. A config that refuses unlisted mints
    /// needs a rule for SOL, so one of 100 SOL is added when `rules` name other mints only, and a
    /// config with no rule counts no mint.
    fn configure(&mut self, rules: &[MintRule], timings: &[TimingRule]) -> Result<Logs, String> {
        let with_sol = rules.iter().any(|rule| rule.mint == spec(&Address::default()));
        let added = (!with_sol && !rules.is_empty()).then(|| cap(Address::default(), 100 * SOL));
        let unlisted = if rules.is_empty() { Unlisted::Unlimited } else { Unlisted::Refuse };
        let args = ConfigureArgs {
            unlisted: unlisted.code(),
            mints: rules.iter().chain(&added).map(mint_args).collect(),
            timings: timings.iter().map(timing_args).collect(),
        };

        self.configure_with(&scope_guard::instruction::Configure { args })
    }

    /// Sends one configure instruction as the scope authority.
    fn configure_with(&mut self, instruction: &impl anchor_lang::InstructionData) -> Result<Logs, String> {
        let configure = self.configure_instruction(instruction);

        self.send(&[configure])
    }

    fn register(&mut self) -> Result<Logs, String> {
        let accounts = vec![
            AccountMeta::new(self.payer.pubkey(), true),
            AccountMeta::new_readonly(self.scope, false),
            AccountMeta::new_readonly(config_address(&self.scope), false),
            AccountMeta::new_readonly(self.principal.pubkey(), false),
            AccountMeta::new(self.counter(), false),
            AccountMeta::new_readonly(Address::default(), false),
        ];

        self.send(&[Instruction {
            program_id: scope_guard::ID,
            accounts,
            data: anchor_lang::InstructionData::data(&scope_guard::instruction::Register {}),
        }])
    }

    /// Schedules the stated action of `seed`, which the payer funds.
    fn schedule(&mut self, seed: u8) -> Result<Logs, String> {
        let schedule = self.schedule_instruction(self.scope, seed);

        self.send(&[schedule])
    }

    fn schedule_instruction(&self, scope: Address, seed: u8) -> Instruction {
        self.schedule_action_instruction(scope, stated(seed))
    }

    fn schedule_action_instruction(&self, scope: Address, action: Vec<u8>) -> Instruction {
        let accounts = vec![
            AccountMeta::new_readonly(EXECUTOR, true),
            AccountMeta::new_readonly(self.principal.pubkey(), true),
            AccountMeta::new_readonly(scope, false),
            AccountMeta::new(counter_address(&scope, &self.principal.pubkey()), false),
            AccountMeta::new(self.payer.pubkey(), true),
            AccountMeta::new_readonly(Address::default(), false),
        ];
        let data = anchor_lang::InstructionData::data(&scope_guard::instruction::Schedule { action });

        Instruction { program_id: scope_guard::ID, accounts, data }
    }

    fn cancel(&mut self, authority: Address, seed: u8) -> Result<Logs, String> {
        let data = anchor_lang::InstructionData::data(&scope_guard::instruction::Cancel { action: stated(seed) });

        self.send(&[self.cancel_instruction(EXECUTOR, authority, data)])
    }

    /// Cancels each schedule of the version accounts of `seed`.
    fn cancel_by_version(&mut self, authority: Address, seed: u8) -> Result<Logs, String> {
        let named = versions(seed);
        let args = CancelByVersionArgs {
            interface: Address::new_from_array(named.interface.0),
            implementation: Address::new_from_array(named.implementation.0),
        };
        let data = anchor_lang::InstructionData::data(&scope_guard::instruction::CancelByVersion { args });

        self.send(&[self.cancel_instruction(EXECUTOR, authority, data)])
    }

    fn cancel_instruction(&self, executor: Address, authority: Address, data: Vec<u8>) -> Instruction {
        let accounts = vec![
            AccountMeta::new_readonly(executor, true),
            AccountMeta::new_readonly(authority, true),
            AccountMeta::new_readonly(self.scope, false),
            AccountMeta::new(self.principal.pubkey(), false),
            AccountMeta::new(self.counter(), false),
        ];

        Instruction { program_id: scope_guard::ID, accounts, data }
    }

    fn release(&mut self) -> Result<Logs, String> {
        let accounts = vec![AccountMeta::new(self.counter(), false), AccountMeta::new(self.principal.pubkey(), false)];
        let data = anchor_lang::InstructionData::data(&scope_guard::instruction::Release {});

        self.send(&[Instruction { program_id: scope_guard::ID, accounts, data }])
    }

    fn lamports(&self, address: &Address) -> u64 {
        self.svm.get_account(address).map_or(0, |account| account.lamports)
    }

    fn counter_len(&self) -> usize {
        self.svm.get_account(&self.counter()).map_or(0, |account| account.data.len())
    }

    fn counter(&self) -> Address {
        counter_address(&self.scope, &self.principal.pubkey())
    }

    fn head(&self, step_count: usize, tracked: &[Address], relay_fee: u64) -> Result<GuardClaimHeadV3, String> {
        let keys: Vec<u8> = tracked.iter().flat_map(|address| address.to_bytes()).collect();

        Ok(GuardClaimHeadV3 {
            version: GUARD_CLAIM_VERSION,
            step_count: u8::try_from(step_count).map_err(debug)?,
            tracked_count: u8::try_from(tracked.len()).map_err(debug)?,
            relay_fee: PodU64::new(relay_fee),
            principal: spec(&self.principal.pubkey()),
            scope: spec(&self.scope),
            tracked_hash: anchor_lang::sha256(&keys),
            ..GuardClaimHeadV3::zeroed()
        })
    }

    fn hook(&self, data: Vec<u8>, tracked: &[Address]) -> Instruction {
        let executor = EXECUTOR;
        let mut accounts = vec![
            AccountMeta::new_readonly(executor, true),
            AccountMeta::new_readonly(self.scope, false),
            AccountMeta::new_readonly(config_address(&self.scope), false),
            AccountMeta::new(self.counter(), false),
            AccountMeta::new_readonly(self.principal.pubkey(), false),
        ];
        accounts.extend(tracked.iter().map(|address| AccountMeta::new_readonly(*address, false)));

        Instruction { program_id: scope_guard::ID, accounts, data }
    }

    fn before(&self, head: &GuardClaimHeadV3, steps: &[Step], tracked: &[Address]) -> Instruction {
        let mut data = [GUARD_BEFORE_V3.as_slice(), bytes_of(head)].concat();
        steps.iter().for_each(|step| data.extend_from_slice(bytes_of(&step.documents)));
        for step in steps {
            data.extend_from_slice(&u16::try_from(step.args.len()).unwrap_or(u16::MAX).to_le_bytes());
            data.extend_from_slice(&step.args);
        }

        self.hook(data, tracked)
    }

    fn after(&self, head: &GuardClaimHeadV3, tracked: &[Address]) -> Instruction {
        self.hook([GUARD_AFTER_V3.as_slice(), bytes_of(head)].concat(), tracked)
    }

    /// One `execute` call of `steps` around `transfer`, with the recipient as the tracked account.
    fn call(&mut self, steps: &[Step], transfer: Instruction, relay_fee: u64) -> Result<Logs, String> {
        let tracked = [self.recipient];
        let head = self.head(steps.len(), &tracked, relay_fee)?;
        let instructions = [self.before(&head, steps, &tracked), transfer, self.after(&head, &tracked)];

        self.send(&instructions)
    }

    /// One `execute` call of one step around `instructions`.
    fn run(&mut self, instructions: &[Instruction], tracked: &[Address]) -> Result<Logs, String> {
        let head = self.head(1, tracked, 0)?;
        let before = self.before(&head, &[step(1, 1)], tracked);
        let hooked = [&[before], instructions, &[self.after(&head, tracked)]].concat();

        self.send(&hooked)
    }

    /// The principal holds `held`, and another wallet has an empty account of the same mint.
    fn hold(&mut self, held: &TokenState) -> Result<Tokens, String> {
        let source = Address::new_unique();
        let empty = TokenState { amount: 0, close_authority: None, ..*held };
        self.svm.set_account(source, held.account(&self.principal.pubkey())).map_err(debug)?;
        self.svm.set_account(self.recipient, empty.account(&Address::new_unique())).map_err(debug)?;

        Ok(Tokens { source, held: *held })
    }

    fn send_tokens(&mut self, tokens: &Tokens, amount: u64) -> Result<Logs, String> {
        let accounts = vec![
            AccountMeta::new(tokens.source, false),
            AccountMeta::new(self.recipient, false),
            AccountMeta::new_readonly(self.principal.pubkey(), true),
        ];
        let data = [[3u8].as_slice(), &amount.to_le_bytes()].concat();
        let transfer = token_instruction(&tokens.held, &data, accounts);

        self.run(&[transfer], &[tokens.source, self.recipient])
    }

    fn send_sol(&mut self, lamports: u64, relay_fee: u64) -> Result<Logs, String> {
        let transfer = system_transfer(&self.principal.pubkey(), &self.recipient, lamports);

        self.call(&[step(1, 1)], transfer, relay_fee)
    }

    /// Sends `instructions` with the payer as the fee payer. No signature is checked.
    fn send(&mut self, instructions: &[Instruction]) -> Result<Logs, String> {
        let message =
            Message::new_with_blockhash(instructions, Some(&self.payer.pubkey()), &self.svm.latest_blockhash());
        let signatures = vec![Default::default(); usize::from(message.header.num_required_signatures)];
        let transaction = VersionedTransaction { signatures, message: VersionedMessage::Legacy(message) };
        let sent = self.svm.send_transaction(transaction);
        self.svm.expire_blockhash();

        sent.map(|sent| sent.logs).map_err(|failed| debug(failed.err))
    }

    fn advance_seconds(&mut self, seconds: i64) {
        let mut clock = self.svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp = clock.unix_timestamp.saturating_add(seconds);
        self.svm.set_sysvar(&clock);
    }
}

#[derive(Clone, Copy)]
struct TokenState {
    program: Address,
    mint: Address,
    amount: u64,
    close_authority: Option<Address>,
}

impl TokenState {
    fn of(mint: Address, amount: u64) -> Self {
        Self { program: TOKEN_PROGRAM, mint, amount, close_authority: None }
    }

    fn account(&self, owner: &Address) -> solana_account::Account {
        let native = self.mint == WRAPPED_SOL;
        let wrapped = if native { self.amount } else { 0 };
        let native_reserve =
            [u32::from(native).to_le_bytes().as_slice(), &(if native { TOKEN_RENT } else { 0 }).to_le_bytes()].concat();
        let close_authority = self.close_authority.unwrap_or_default();
        let data = [
            self.mint.as_ref(),
            owner.as_ref(),
            &self.amount.to_le_bytes(),
            &[0; 36],
            &[1],
            &native_reserve,
            &[0; 8],
            &u32::from(self.close_authority.is_some()).to_le_bytes(),
            close_authority.as_ref(),
        ];

        account(self.program, TOKEN_RENT.saturating_add(wrapped), data.concat())
    }
}

/// A token account of the principal.
struct Tokens {
    source: Address,
    held: TokenState,
}

fn token_instruction(held: &TokenState, data: &[u8], accounts: Vec<AccountMeta>) -> Instruction {
    Instruction { program_id: held.program, accounts, data: data.to_vec() }
}

fn debug(error: impl core::fmt::Debug) -> String {
    format!("{error:?}")
}

fn spec(address: &Address) -> SpecAddress {
    SpecAddress(address.to_bytes())
}

fn account(owner: Address, lamports: u64, data: Vec<u8>) -> solana_account::Account {
    solana_account::Account { lamports, data, owner, executable: false, rent_epoch: 0 }
}

fn system_transfer(from: &Address, to: &Address, lamports: u64) -> Instruction {
    let accounts = vec![AccountMeta::new(*from, true), AccountMeta::new(*to, false)];
    let data = [2u32.to_le_bytes().as_slice(), &lamports.to_le_bytes()].concat();

    Instruction { program_id: Address::default(), accounts, data }
}

/// The interface `interface` names, at major version 0, of the organization `org{interface}`.
fn action(interface: u8) -> InterfaceRef {
    InterfaceRef { organization: format!("org{interface}"), name: format!("action{interface}"), major: 0 }
}

/// The registry account of the organization `name`.
fn organization(name: &str) -> SpecAddress {
    let name_hash = anchor_lang::sha256(name.as_bytes());
    let seeds: [&[u8]; 2] = [intents_spec::registry::ORGANIZATION_SEED, &name_hash];

    spec(&Address::find_program_address(&seeds, &REGISTRY).0)
}

/// An intent with no input.
fn intent() -> Vec<u8> {
    let inputs: &[intents_spec::Text] = &[];
    let builder = intents_spec::wire::Builder::<intents_spec::IntentDoc> {
        flags: Reserved::ZERO,
        intent_inputs: inputs,
        pool: &[],
    };

    builder.build().unwrap_or_default()
}

/// The version accounts of the action of `seed`.
fn versions(seed: u8) -> intents_spec::IntentVersions {
    intents_spec::IntentVersions {
        interface: SpecAddress([seed; 32]),
        implementation: SpecAddress([seed.wrapping_add(100); 32]),
    }
}

/// The action of `seed` as `guard.schedule` states it.
fn stated(seed: u8) -> Vec<u8> {
    intents_spec::Versioned { versions: versions(seed), bytes: &intent() }.to_vec()
}

/// A step of a before claim, with its `StepArgs` in borsh.
struct Step {
    documents: GuardStepV3,
    args: Vec<u8>,
}

/// The `StepArgs` of a step of `intent` that reads no earlier step.
fn step_args(intent: &[u8]) -> Vec<u8> {
    let intent_len = u32::try_from(intent.len()).unwrap_or(u32::MAX).to_le_bytes();
    let empty = 0u32.to_le_bytes();

    [&intent_len[..], intent, &empty, &empty, &0u64.to_le_bytes(), &empty, &[0], &empty, &empty, &[0], &[0]].concat()
}

/// A step of interface `interface`, whose action is the action of `seed`.
fn step(interface: u8, seed: u8) -> Step {
    let named = action(interface);
    let name_hash = anchor_lang::sha256(named.name.as_bytes());
    let id = DocumentIdV1 { publisher: organization(&named.organization), name_hash, ..Default::default() };
    let documents = GuardStepV3 { versions: versions(seed), interface: id, implementation: id };

    Step { documents, args: step_args(&intent()) }
}

fn cap(mint: Address, amount: u64) -> MintRule {
    MintRule {
        mint: spec(&mint),
        window_seconds: PodU32::new(20),
        mode: MintMode::Amount.into(),
        reserved: Reserved::ZERO,
        limit: PodU64::new(amount),
    }
}

fn timing(interface: u8, delay: u32, cooldown: u32) -> TimingRule {
    TimingRule {
        interface: scope_guard::interface_key(&step(interface, 0).documents.interface),
        delay: PodU32::new(delay),
        cooldown: PodU32::new(cooldown),
        delay_since: PodU64::new(0),
    }
}

fn refused_by(failed: &Result<Logs, String>, error: GuardError) -> bool {
    let code = format!("{:?}", anchor_lang::prelude::ProgramError::from(error));

    failed.as_ref().is_err_and(|error_text| error_text.contains(&code))
}

fn refused_with(failed: &Result<Logs, String>, error: &str) -> bool {
    failed.as_ref().is_err_and(|error_text| error_text.contains(error))
}

#[test]
fn the_breaker_refuses_a_second_send_until_the_window_decays() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    harness.send_sol(800_000_000, 0).unwrap();

    assert!(refused_by(&harness.send_sol(800_000_000, 0), GuardError::SpendLimit));
    harness.advance_seconds(20);
    harness.send_sol(800_000_000, 0).unwrap();
}

#[test]
fn the_relay_fee_counts_against_the_breaker() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();

    assert!(refused_by(&harness.send_sol(SOL, 1), GuardError::SpendLimit));
    harness.send_sol(SOL, 0).unwrap();
}

#[test]
fn a_hook_needs_the_signature_of_its_own_executor() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let head = harness.head(1, &[], 0).unwrap();
    let mut unsigned = harness.before(&head, &[step(1, 1)], &[]);
    unsigned.accounts[0].is_signer = false;
    assert!(refused_with(&harness.send(&[unsigned]), "MissingRequiredSignature"));

    let other = Address::find_program_address(&[EXECUTOR_SEED, Address::new_unique().as_ref()], &REGISTRY).0;
    let mut foreign = harness.before(&head, &[step(1, 1)], &[]);
    foreign.accounts[0].pubkey = other;
    let wrong_address =
        format!("{:?}", anchor_lang::prelude::ProgramError::from(anchor_lang::ErrorCode::ConstraintAddress));
    assert!(refused_with(&harness.send(&[foreign]), &wrong_address));
}

#[test]
fn a_claim_of_another_scope_or_principal_fails() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let head = harness.head(1, &[], 0).unwrap();

    for claimed in [
        (GuardClaimHeadV3 { principal: SpecAddress([9; 32]), ..head }, GuardError::WrongWallet),
        (GuardClaimHeadV3 { scope: SpecAddress([9; 32]), ..head }, GuardError::WrongScope),
    ] {
        let (claimed, refusal) = claimed;
        let before = harness.before(&claimed, &[step(1, 1)], &[]);
        assert!(refused_by(&harness.send(&[before]), refusal));
    }
}

#[test]
fn an_account_of_another_scope_or_wallet_is_refused() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let head = harness.head(1, &[], 0).unwrap();
    let before = harness.before(&head, &[step(1, 1)], &[]);
    let after = harness.after(&head, &[]);

    for (field, refusal) in [(1, GuardError::WrongScope), (4, GuardError::WrongWallet)] {
        let mut wrong_before = before.clone();
        wrong_before.accounts[field].pubkey = Address::new_unique();
        assert!(refused_by(&harness.send(&[wrong_before]), refusal));

        let mut wrong_after = after.clone();
        wrong_after.accounts[field].pubkey = Address::new_unique();
        assert!(refused_by(&harness.send(&[before.clone(), wrong_after]), refusal));
    }

    harness.send(&[before, after]).unwrap();
    let mut schedule = harness.schedule_instruction(harness.scope, 1);
    schedule.accounts[2].pubkey = Address::new_unique();
    assert!(refused_by(&harness.send(&[schedule]), GuardError::WrongScope));
}

#[test]
fn the_after_hook_needs_an_open_before_hook() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let after = harness.after(&harness.head(1, &[], 0).unwrap(), &[]);

    assert!(refused_by(&harness.send(&[after]), GuardError::NoCallOpen));
}

#[test]
fn the_after_hook_needs_the_tracked_set_and_the_step_count_of_the_before_hook() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let tracked = [harness.recipient];
    let before = harness.before(&harness.head(1, &tracked, 0).unwrap(), &[step(1, 1)], &tracked);

    let untracked = harness.after(&harness.head(1, &[], 0).unwrap(), &[]);
    assert!(refused_by(&harness.send(&[before.clone(), untracked]), GuardError::CallDiffers));
    let recounted = harness.after(&harness.head(2, &tracked, 0).unwrap(), &tracked);
    assert!(refused_by(&harness.send(&[before, recounted]), GuardError::CallDiffers));
}

#[test]
fn the_tracked_accounts_must_match_the_claimed_hash_and_counts() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let tracked = [harness.recipient];
    let head = harness.head(1, &tracked, 0).unwrap();

    let swapped = harness.before(&head, &[step(1, 1)], &[Address::new_unique()]);
    assert!(refused_by(&harness.send(&[swapped]), GuardError::WrongTrackedAccounts));
    let tailed = harness.before(&GuardClaimHeadV3 { tail_count: 1, ..head }, &[step(1, 1)], &tracked);
    assert!(refused_by(&harness.send(&[tailed]), GuardError::WrongTrackedAccounts));
}

#[test]
fn an_interface_cannot_run_again_inside_its_cooldown() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 0, 12)]).unwrap();
    harness.send_sol(SOL, 0).unwrap();

    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::Cooldown));
    harness.advance_seconds(12);
    harness.send_sol(SOL, 0).unwrap();
}

#[test]
fn two_steps_of_one_interface_in_one_call_meet_its_cooldown() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 0, 12)]).unwrap();
    let transfer = system_transfer(&harness.principal.pubkey(), &harness.recipient, 100_000_000);

    assert!(refused_by(&harness.call(&[step(1, 1), step(1, 2)], transfer.clone(), 0), GuardError::Cooldown));
    harness.call(&[step(1, 1), step(2, 2)], transfer, 0).unwrap();
}

#[test]
fn a_delayed_run_takes_its_schedule_once() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 10, 0)]).unwrap();
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::Delay));

    harness.schedule(1).unwrap();
    assert!(refused_by(&harness.schedule(1), GuardError::AlreadyScheduled));
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::Delay));
    harness.advance_seconds(10);
    harness.send_sol(SOL, 0).unwrap();
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::Delay));
}

#[test]
fn each_delayed_step_needs_its_own_schedule() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 10, 0)]).unwrap();
    harness.schedule(1).unwrap();
    harness.advance_seconds(10);
    let transfer = system_transfer(&harness.principal.pubkey(), &harness.recipient, 100_000_000);

    assert!(refused_by(&harness.call(&[step(1, 1), step(1, 2)], transfer.clone(), 0), GuardError::Delay));
    harness.schedule(2).unwrap();
    harness.advance_seconds(10);
    harness.call(&[step(1, 1), step(1, 2)], transfer, 0).unwrap();
}

/// The guard limits only what it measures. The principal's outflow counts, and the account of an
/// unknown kind that receives it counts nothing.
#[test]
fn a_call_that_writes_an_account_of_an_unknown_kind_passes_uncounted() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let pool = account(Address::new_from_array([0x55; 32]), SOL, vec![1, 2, 3]);
    harness.svm.set_account(harness.recipient, pool).unwrap();

    harness.send_sol(600_000_000, 0).unwrap();
    assert_eq!(harness.svm.get_account(&harness.recipient).map(|pool| pool.lamports), Some(SOL + 600_000_000));
    assert!(refused_by(&harness.send_sol(600_000_000, 0), GuardError::SpendLimit));
}

#[test]
fn a_token_send_counts_against_the_limit_of_its_mint() {
    for program in [TOKEN_PROGRAM, TOKEN_2022_PROGRAM] {
        let mut harness = Harness::new(&[cap(USDC, 2_000_000)], &[]).unwrap();
        let held = TokenState { program, ..TokenState::of(USDC, 5_000_000) };
        let tokens = harness.hold(&held).unwrap();

        harness.send_tokens(&tokens, 1_000_000).unwrap();
        assert!(refused_by(&harness.send_tokens(&tokens, 1_500_000), GuardError::SpendLimit));
    }
}

#[test]
fn a_percent_limit_is_a_share_of_the_balance_before_the_call() {
    let half = MintRule { mode: MintMode::Percent.into(), limit: PodU64::new(5_000), ..cap(USDC, 0) };
    let mut harness = Harness::new(&[half], &[]).unwrap();
    let tokens = harness.hold(&TokenState::of(USDC, 5_000_000)).unwrap();

    assert!(refused_by(&harness.send_tokens(&tokens, 2_500_001), GuardError::SpendLimit));
    harness.send_tokens(&tokens, 2_500_000).unwrap();
}

/// The principal can send wrapped SOL from an account that another key can close.
#[test]
fn a_wrapped_sol_send_counts_against_the_limit_of_sol() {
    for close_authority in [None, Some(Address::new_unique())] {
        let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
        let held = TokenState { close_authority, ..TokenState::of(WRAPPED_SOL, 3 * SOL) };
        let tokens = harness.hold(&held).unwrap();

        assert!(refused_by(&harness.send_tokens(&tokens, SOL + 1), GuardError::SpendLimit));
        harness.send_tokens(&tokens, SOL).unwrap();
    }
}

/// The close authority can take the SOL that the principal wraps.
#[test]
fn sol_wrapped_into_an_account_that_another_key_can_close_is_a_loss() {
    for (close_authority, passes) in [(None, true), (Some(Address::new_unique()), false)] {
        let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
        let held = TokenState { close_authority, ..TokenState::of(WRAPPED_SOL, 3 * SOL) };
        let tokens = harness.hold(&held).unwrap();
        let tracked = [tokens.source];
        let wrap = [
            system_transfer(&harness.principal.pubkey(), &tokens.source, 2 * SOL),
            token_instruction(&held, &[17], vec![AccountMeta::new(tokens.source, false)]),
        ];

        let sent = harness.run(&wrap, &tracked);
        assert_eq!(sent.is_ok(), passes, "{sent:?}");
        assert!(passes || refused_by(&sent, GuardError::SpendLimit));
    }
}

/// A wrapped SOL account of another key, which the principal can only close. Its owner can still
/// move the SOL out, so SOL sent into it is a loss.
#[test]
fn sol_sent_into_an_account_that_the_principal_can_only_close_is_a_loss() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let closed_by_principal = Address::new_unique();
    let held = TokenState { close_authority: Some(harness.principal.pubkey()), ..TokenState::of(WRAPPED_SOL, 0) };
    harness.svm.set_account(closed_by_principal, held.account(&Address::new_unique())).unwrap();
    let send = system_transfer(&harness.principal.pubkey(), &closed_by_principal, 2 * SOL);

    let sent = harness.run(&[send], &[closed_by_principal]);
    assert!(refused_by(&sent, GuardError::SpendLimit), "{sent:?}");
}

#[test]
fn a_close_authority_given_away_counts_the_entire_wrapped_balance() {
    let mut harness = Harness::new(&[cap(Address::default(), 2 * SOL)], &[]).unwrap();
    let held = TokenState::of(WRAPPED_SOL, 3 * SOL);
    let tokens = harness.hold(&held).unwrap();
    let data = [[6u8, 3, 1].as_slice(), Address::new_unique().as_ref()].concat();
    let accounts =
        vec![AccountMeta::new(tokens.source, false), AccountMeta::new_readonly(harness.principal.pubkey(), true)];
    let give_away = token_instruction(&held, &data, accounts);

    assert!(refused_by(&harness.run(&[give_away], &[tokens.source]), GuardError::SpendLimit));
}

#[test]
fn an_approval_counts_its_allowance_as_spent() {
    let kinds = [(TOKEN_PROGRAM, USDC, USDC), (TOKEN_2022_PROGRAM, USDC, USDC)];
    for (program, mint, limited) in kinds.into_iter().chain([(TOKEN_PROGRAM, WRAPPED_SOL, Address::default())]) {
        let mut harness = Harness::new(&[cap(limited, 20_000_000)], &[]).unwrap();
        let held = TokenState { program, ..TokenState::of(mint, 50_000_000) };
        let tokens = harness.hold(&held).unwrap();
        let principal = harness.principal.pubkey();
        let approve = |allowance: u64| {
            let accounts = vec![
                AccountMeta::new(tokens.source, false),
                AccountMeta::new_readonly(Address::new_from_array([7; 32]), false),
                AccountMeta::new_readonly(principal, true),
            ];
            token_instruction(&held, &[[4u8].as_slice(), &allowance.to_le_bytes()].concat(), accounts)
        };

        assert!(refused_by(&harness.run(&[approve(20_000_001)], &[tokens.source]), GuardError::SpendLimit));
        harness.run(&[approve(20_000_000)], &[tokens.source]).unwrap();
    }
}

#[test]
fn an_assignment_of_the_principal_counts_its_entire_balance() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let principal = harness.principal.pubkey();
    let data = [1u32.to_le_bytes().as_slice(), scope_guard::ID.as_ref()].concat();
    let assign =
        Instruction { program_id: Address::default(), accounts: vec![AccountMeta::new(principal, true)], data };

    assert!(refused_by(&harness.call(&[step(1, 1)], assign, 0), GuardError::SpendLimit));
    assert_eq!(harness.svm.get_account(&principal).map(|wallet| wallet.owner), Some(Address::default()));
}

/// A schedule has no end. It waits until a run takes it or a cancel removes it.
#[test]
fn a_schedule_has_no_end() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 10, 0)]).unwrap();
    harness.schedule(1).unwrap();
    harness.advance_seconds(365 * 24 * 3_600);

    harness.send_sol(SOL, 0).unwrap();
}

/// A run without a delay reads no schedule, so its entry stays. A delay that comes back starts after
/// the entry, so the entry lets nothing run until a cancel and a new schedule.
#[test]
fn a_run_without_a_delay_leaves_its_schedule() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 10, 0)]).unwrap();
    harness.schedule(1).unwrap();
    let scheduled = harness.counter_len();
    harness.remove_timing(1).unwrap();
    harness.send_sol(SOL, 0).unwrap();
    assert_eq!(harness.counter_len(), scheduled);

    harness.advance_seconds(1);
    harness.set_timing(1, 10, 0).unwrap();
    harness.advance_seconds(10);
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::ScheduledBeforeDelay));
    assert_eq!(harness.counter_len(), scheduled);
}

/// A schedule made before a delay is added does not meet it, and one made after it does once its
/// wait passes.
#[test]
fn only_a_schedule_made_after_the_delay_was_added_counts() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[]).unwrap();
    harness.schedule(1).unwrap();
    harness.advance_seconds(1);
    harness.set_timing(1, 10, 0).unwrap();
    harness.advance_seconds(10);
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::ScheduledBeforeDelay));

    harness.cancel(harness.principal.pubkey(), 1).unwrap();
    harness.schedule(1).unwrap();
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::Delay));
    harness.advance_seconds(10);
    harness.send_sol(SOL, 0).unwrap();
}

/// A raised delay restarts each waiting schedule of its interface. A lowered or an unchanged delay
/// keeps them.
#[test]
fn a_raised_delay_restarts_the_waiting_schedules_and_a_lowered_one_keeps_them() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 10, 0)]).unwrap();
    harness.schedule(1).unwrap();
    harness.advance_seconds(1);
    harness.set_timing(1, 10, 5).unwrap();
    harness.set_timing(1, 5, 0).unwrap();
    harness.advance_seconds(5);
    harness.send_sol(SOL, 0).unwrap();

    harness.schedule(1).unwrap();
    harness.advance_seconds(1);
    harness.set_timing(1, 20, 0).unwrap();
    harness.advance_seconds(20);
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::ScheduledBeforeDelay));
}

/// The guard's schedule and cancels need the signature of the registry's executor PDA, so only a
/// registry step whose text renders the action changes the schedules.
#[test]
fn a_schedule_or_a_cancel_needs_the_executor() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 10, 0)]).unwrap();
    let mut unsigned = harness.schedule_instruction(harness.scope, 1);
    unsigned.accounts[0].is_signer = false;
    assert!(harness.send(&[unsigned]).is_err());

    let mut other = harness.schedule_instruction(harness.scope, 1);
    other.accounts[0].pubkey = harness.principal.pubkey();
    assert!(harness.send(&[other]).is_err());

    harness.schedule(1).unwrap();
    let data = anchor_lang::InstructionData::data(&scope_guard::instruction::Cancel { action: stated(1) });
    let wallet = harness.principal.pubkey();
    let cancel = harness.cancel_instruction(harness.payer.pubkey(), wallet, data);
    assert!(harness.send(&[cancel]).is_err());
}

/// A cancel by version removes each schedule of an action of the two version accounts, and leaves
/// the others.
#[test]
fn a_cancel_by_version_removes_each_schedule_of_its_versions() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 10, 0)]).unwrap();
    harness.schedule(1).unwrap();
    harness.schedule(2).unwrap();
    let wallet = harness.principal.pubkey();

    assert!(refused_by(&harness.cancel_by_version(harness.payer.pubkey(), 1), GuardError::NotCanceller));
    harness.cancel_by_version(wallet, 1).unwrap();
    assert!(refused_by(&harness.cancel_by_version(wallet, 1), GuardError::NotScheduled));
    harness.advance_seconds(10);
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::Delay));
    harness.cancel(harness.authority.pubkey(), 2).unwrap();
}

#[test]
fn the_scope_authority_or_the_wallet_cancels_a_schedule() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 10, 0)]).unwrap();
    harness.schedule(1).unwrap();
    harness.schedule(2).unwrap();
    harness.advance_seconds(10);

    assert!(refused_by(&harness.cancel(harness.payer.pubkey(), 1), GuardError::NotCanceller));
    harness.cancel(harness.authority.pubkey(), 1).unwrap();
    harness.cancel(harness.principal.pubkey(), 2).unwrap();
    assert!(refused_by(&harness.cancel(harness.principal.pubkey(), 2), GuardError::NotScheduled));
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::Delay));
}

/// Each schedule grows the counter by its entry, and the rent payer funds the bytes. A run frees
/// the entry and keeps its rent in the counter, which the next schedule spends first. A release
/// and a cancel return the spare rent to the wallet.
#[test]
fn the_counter_grows_by_each_schedule_and_returns_the_rent_to_the_wallet() {
    let mut harness = Harness::new(&[cap(Address::default(), 30 * SOL)], &[timing(1, 10, 0)]).unwrap();
    let empty = harness.counter_len();
    let entry = 16 + stated(1).len();
    for seed in 1..=20 {
        harness.schedule(seed).unwrap();
    }

    assert_eq!(harness.counter_len(), empty + 20 * entry);
    let funded = harness.lamports(&harness.counter());
    harness.advance_seconds(10);
    harness.send_sol(SOL, 0).unwrap();
    assert_eq!((harness.counter_len(), harness.lamports(&harness.counter())), (empty + 19 * entry, funded));

    harness.schedule(1).unwrap();
    assert_eq!((harness.counter_len(), harness.lamports(&harness.counter())), (empty + 20 * entry, funded));

    harness.advance_seconds(10);
    harness.send_sol(SOL, 0).unwrap();
    let rent = |harness: &Harness| harness.svm.minimum_balance_for_rent_exemption(harness.counter_len());
    let wallet = harness.lamports(&harness.principal.pubkey());
    harness.release().unwrap();
    assert_eq!(harness.lamports(&harness.counter()), rent(&harness));
    assert_eq!(harness.lamports(&harness.principal.pubkey()) - wallet, funded - rent(&harness));

    let wallet = harness.lamports(&harness.principal.pubkey());
    let held = harness.lamports(&harness.counter());
    harness.cancel(harness.principal.pubkey(), 2).unwrap();
    assert_eq!(harness.counter_len(), empty + 18 * entry);
    assert_eq!(harness.lamports(&harness.counter()), rent(&harness));
    assert_eq!(harness.lamports(&harness.principal.pubkey()) - wallet, held - rent(&harness));
}

/// Each instruction that loads the scope refuses one of another version or with trailing bytes.
#[test]
fn a_malformed_scope_is_refused() {
    let mut harness = Harness::new(&[], &[]).unwrap();
    let scope = harness.svm.get_account(&harness.scope).unwrap();
    let mut unknown_version = scope.clone();
    unknown_version.data[8] = SCOPE_VERSION + 1;
    let mut trailing = scope;
    trailing.data.push(0);

    for malformed in [unknown_version, trailing] {
        harness.svm.set_account(harness.scope, malformed).unwrap();

        assert!(refused_by(&harness.configure(&[], &[]), GuardError::BadScope));
        assert!(refused_by(&harness.register(), GuardError::BadScope));
        assert!(refused_by(&harness.cancel(harness.authority.pubkey(), 1), GuardError::BadScope));
    }
}

/// The units of each hook of a SOL send. The bounds are the measured costs, rounded up.
#[test]
fn the_hooks_of_a_sol_send_stay_inside_their_budget() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let logs = harness.send_sol(500_000_000, 0).unwrap();
    let prefix = format!("Program {} consumed ", scope_guard::ID);
    let units: Vec<u64> =
        logs.iter().filter_map(|line| line.strip_prefix(&prefix)?.split_once(' ')?.0.parse().ok()).collect();

    assert!(matches!(units.as_slice(), [before, after] if *before <= 3_100 && *after <= 2_600), "{units:?}");
}

/// The compute units of each guard instruction that `logs` records, in order.
fn guard_units(logs: &[String]) -> Vec<u64> {
    let prefix = format!("Program {} consumed ", scope_guard::ID);

    logs.iter().filter_map(|line| line.strip_prefix(&prefix)?.split_once(' ')?.0.parse().ok()).collect()
}

/// `count` mint rules, SOL first, and `count` timings, one of them for the step's interface.
fn rules_of(count: u8) -> (Vec<MintRule>, Vec<TimingRule>) {
    let mints = (0..count).map(|at| cap(Address::new_from_array([at; 32]), 100 * SOL)).collect();
    let mut timings: Vec<TimingRule> = (1..=count).map(|interface| timing(interface, 0, 0)).collect();
    timings.sort_by_key(|rule| rule.interface);

    (mints, timings)
}

/// The cost of the before hook of one SOL send, by the number of waiting schedules. The delayed
/// run's schedule is the last one, so its walk reads every entry. A run without a delay reads none.
/// A cancel of the last entry walks every entry too.
#[test]
fn measure_the_before_hook_by_the_number_of_waiting_schedules() {
    for waiting in [1u8, 10, 50] {
        let mut harness = Harness::new(&[cap(Address::default(), 100 * SOL)], &[timing(1, 10, 0)]).unwrap();
        (2..=waiting).try_for_each(|seed| harness.schedule(seed).map(drop)).unwrap();
        harness.schedule(1).unwrap();
        harness.advance_seconds(10);
        let delayed = guard_units(&harness.send_sol(100_000_000, 0).unwrap());
        harness.schedule(1).unwrap();
        let transfer = system_transfer(&harness.principal.pubkey(), &harness.recipient, 100_000_000);
        let normal = guard_units(&harness.call(&[step(2, 0)], transfer, 0).unwrap());
        let schedule = guard_units(&harness.schedule(waiting.saturating_add(1)).unwrap());
        let cancel = guard_units(&harness.cancel(harness.principal.pubkey(), waiting.saturating_add(1)).unwrap());

        println!(
            "MEASURE scope guard, {waiting} waiting: delayed run before {} CU, run without a delay before {} CU, schedule {} CU, cancel of the last {} CU",
            delayed[0], normal[0], schedule[0], cancel[0],
        );
    }
}

/// The action of `index`, whose version accounts differ from those of every other index.
fn numbered(index: u16) -> Vec<u8> {
    let [low, high] = index.to_le_bytes();
    let versions = intents_spec::IntentVersions {
        interface: SpecAddress([[low, high, 1].as_slice(), &[0; 29]].concat().try_into().unwrap_or_default()),
        implementation: SpecAddress([[low, high, 2].as_slice(), &[0; 29]].concat().try_into().unwrap_or_default()),
    };

    intents_spec::Versioned { versions, bytes: &intent() }.to_vec()
}

/// A counter holds `MAX_SCHEDULES` entries and refuses one more. A cancel of the last entry walks
/// every entry and still lands.
#[test]
fn the_counter_refuses_a_schedule_past_the_most_and_cancels_the_last() {
    let mut harness = Harness::new(&[cap(Address::default(), 100 * SOL)], &[timing(1, 10, 0)]).unwrap();
    let most = u16::try_from(intents_spec::registry::guard::schedule::MAX_SCHEDULES).unwrap();
    for index in 0..most {
        harness.send(&[harness.schedule_action_instruction(harness.scope, numbered(index))]).unwrap();
    }

    let one_more = harness.schedule_action_instruction(harness.scope, numbered(most));
    assert!(refused_by(&harness.send(&[one_more]), GuardError::SchedulesFull));

    let data = anchor_lang::InstructionData::data(&scope_guard::instruction::Cancel { action: numbered(most - 1) });
    let cancel = harness.cancel_instruction(EXECUTOR, harness.principal.pubkey(), data);
    let units = guard_units(&harness.send(&[cancel]).unwrap());
    println!("MEASURE scope guard, cancel of the last of {most} schedules: {} CU", units[0]);

    harness.send(&[harness.schedule_action_instruction(harness.scope, numbered(most))]).unwrap();
}

/// The cost of the two hooks around one SOL send, by the number of rules of each kind.
#[test]
fn measure_the_hooks_by_the_number_of_rules() {
    for count in [1, 8, 32] {
        let (mints, timings) = rules_of(count);
        let mut harness = Harness::new(&mints, &timings).unwrap();
        let units = guard_units(&harness.send_sol(100_000_000, 0).unwrap());

        println!("MEASURE scope guard, {count} rules of each kind: before {} CU, after {} CU", units[0], units[1]);
    }
}

impl Harness {
    /// Edits the scope's header, as a registry change would.
    fn edit_scope(&mut self, edit: impl FnOnce(&mut ScopeHeader)) -> Result<(), String> {
        let mut scope = self.svm.get_account(&self.scope).ok_or("no scope")?;
        let stored = scope.data.get_mut(SCOPE_DISCRIMINATOR.len()..).and_then(|data| data.get_mut(..HEADER_LEN));
        let stored = stored.ok_or("short scope")?;
        let mut header = *bytemuck::from_bytes::<ScopeHeader>(stored);
        edit(&mut header);
        stored.copy_from_slice(bytes_of(&header));

        self.svm.set_account(self.scope, scope).map_err(debug)
    }

    /// Names this guard and its config in the scope, so the guard is in force, with a loosening
    /// delay of `delay_hours`.
    fn put_in_force(&mut self, delay_hours: u16) -> Result<(), String> {
        let target = GuardTarget {
            program: spec(&scope_guard::ID),
            config: spec(&config_address(&self.scope)),
            executor: spec(&EXECUTOR),
            executor_bump: 254,
            reserved: Reserved::ZERO,
        };
        let mut guards = ScopeGuardsV3::NONE;
        guards.count = 1;
        guards.guards[0] = target;

        self.edit_scope(|header| {
            header.guards = guards;
            header.loosen_delay_hours = PodU16::new(delay_hours);
        })
    }

    /// One call of one step: `steps` between the hooks, then a SOL send of `lamports`.
    fn call_with(&mut self, steps: &[Instruction], lamports: u64) -> Result<Logs, String> {
        let tracked = [self.recipient];
        let head = self.head(1, &tracked, 0)?;
        let send = system_transfer(&self.principal.pubkey(), &self.recipient, lamports);
        let call =
            [&[self.before(&head, &[step(1, 1)], &tracked)], steps, &[send, self.after(&head, &tracked)]].concat();

        self.send(&call)
    }

    fn set_lock(&mut self, lock: ScopeLock) -> Result<(), String> {
        self.edit_scope(|header| header.lock = lock.into())
    }

    fn set_mint_rule(&mut self, rule: &MintRule) -> Result<Logs, String> {
        self.configure_with(&scope_guard::instruction::SetMintRule { rule: mint_args(rule) })
    }

    fn remove_mint_rule(&mut self, mint: Address) -> Result<Logs, String> {
        self.configure_with(&scope_guard::instruction::RemoveMintRule { mint })
    }

    fn set_timing(&mut self, interface: u8, delay: u32, cooldown: u32) -> Result<Logs, String> {
        let args = InterfaceTimingArgs { interface: action(interface), delay, cooldown };

        self.configure_with(&scope_guard::instruction::SetTiming { args })
    }

    fn remove_timing(&mut self, interface: u8) -> Result<Logs, String> {
        self.configure_with(&scope_guard::instruction::RemoveTiming { interface: action(interface) })
    }

    fn set_unlisted(&mut self, unlisted: Unlisted) -> Result<Logs, String> {
        self.configure_with(&scope_guard::instruction::SetUnlisted { unlisted: unlisted.code() })
    }

    /// The configure instruction of `instruction`, for a transaction that holds other instructions.
    fn configure_instruction(&self, instruction: &impl anchor_lang::InstructionData) -> Instruction {
        let accounts = vec![
            AccountMeta::new(self.authority.pubkey(), true),
            AccountMeta::new_readonly(self.scope, false),
            AccountMeta::new(config_address(&self.scope), false),
            AccountMeta::new_readonly(Address::default(), false),
        ];

        Instruction { program_id: scope_guard::ID, accounts, data: instruction.data() }
    }
}

#[test]
fn a_send_at_the_limit_passes_and_one_unit_more_is_refused() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    assert!(refused_by(&harness.send_sol(SOL + 1, 0), GuardError::SpendLimit));

    harness.send_sol(SOL - 1, 0).unwrap();
    assert!(refused_by(&harness.send_sol(2, 0), GuardError::SpendLimit));
    harness.send_sol(1, 0).unwrap();
}

/// A debt decays linearly over the window of 20 seconds. The guard rounds the rest of a debt up.
#[test]
fn the_debt_decays_linearly_and_is_gone_at_the_end_of_the_window() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    harness.send_sol(SOL, 0).unwrap();

    harness.advance_seconds(10);
    assert!(refused_by(&harness.send_sol(HALF_SOL + 1, 0), GuardError::SpendLimit));
    harness.send_sol(HALF_SOL, 0).unwrap();

    harness.advance_seconds(19);
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::SpendLimit));
    harness.advance_seconds(1);
    harness.send_sol(SOL, 0).unwrap();
}

#[test]
fn an_unlisted_mint_loses_nothing_under_refuse_and_any_amount_under_unlimited() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let tokens = harness.hold(&TokenState::of(USDC, 5_000_000)).unwrap();
    assert!(refused_by(&harness.send_tokens(&tokens, 1), GuardError::SpendLimit));

    harness.set_unlisted(Unlisted::Unlimited).unwrap();
    harness.send_tokens(&tokens, 5_000_000).unwrap();
    assert!(refused_by(&harness.send_sol(SOL + 1, 0), GuardError::SpendLimit));
}

#[test]
fn a_config_that_refuses_unlisted_mints_needs_a_rule_for_sol() {
    let mut harness = Harness::new(&[], &[]).unwrap();
    let mints = vec![mint_args(&cap(USDC, 1))];
    let args = ConfigureArgs { unlisted: Unlisted::Refuse.code(), mints, timings: vec![] };
    let configure = scope_guard::instruction::Configure { args };
    assert!(refused_by(&harness.configure_with(&configure), GuardError::NoSolCap));

    harness.set_mint_rule(&cap(Address::default(), SOL)).unwrap();
    harness.set_unlisted(Unlisted::Refuse).unwrap();
    assert!(refused_by(&harness.remove_mint_rule(Address::default()), GuardError::NoSolCap));
}

#[test]
fn single_rule_steps_add_change_and_remove_one_rule() {
    let mut harness = Harness::new(&[], &[]).unwrap();
    harness.set_mint_rule(&cap(Address::default(), SOL)).unwrap();
    assert!(refused_by(&harness.send_sol(SOL + 1, 0), GuardError::SpendLimit));

    harness.set_mint_rule(&cap(Address::default(), 3 * SOL)).unwrap();
    harness.send_sol(SOL + 1, 0).unwrap();
    harness.remove_mint_rule(Address::default()).unwrap();
    harness.send_sol(SOL, 0).unwrap();
    assert!(refused_by(&harness.remove_mint_rule(Address::default()), GuardError::NoRule));

    harness.set_timing(1, 10, 0).unwrap();
    assert!(refused_by(&harness.send_sol(1, 0), GuardError::Delay));

    harness.remove_timing(1).unwrap();
    harness.send_sol(1, 0).unwrap();
    assert!(refused_by(&harness.remove_timing(1), GuardError::NoRule));
}

#[test]
fn the_config_holds_the_maximum_number_of_mint_rules_and_refuses_one_more() {
    let mut harness = Harness::new(&[], &[]).unwrap();
    let maximum = u8::try_from(scope_guard::state::MAX_MINTS).unwrap();
    for at in 0..maximum {
        harness.set_mint_rule(&cap(Address::new_from_array([at; 32]), SOL)).unwrap();
    }

    let one_more = cap(Address::new_from_array([maximum; 32]), SOL);
    assert!(refused_by(&harness.set_mint_rule(&one_more), GuardError::BadConfig));
    harness.set_mint_rule(&cap(Address::new_from_array([0; 32]), 2 * SOL)).unwrap();
    harness.send_sol(SOL, 0).unwrap();
}

/// Under `Refuse`, a mint without a rule loses nothing, so the removal of a rule narrows the config.
#[test]
fn a_narrow_only_scope_lowers_a_limit_and_refuses_to_raise_it() {
    let rules = [cap(Address::default(), 2 * SOL), cap(USDC, 5)];
    let mut harness = Harness::new(&rules, &[timing(1, 0, 12)]).unwrap();
    harness.set_lock(ScopeLock::NarrowOnly).unwrap();

    assert!(refused_by(&harness.set_mint_rule(&cap(Address::default(), 3 * SOL)), GuardError::ScopeLocked));
    assert!(refused_by(&harness.set_unlisted(Unlisted::Unlimited), GuardError::ScopeLocked));
    assert!(refused_by(&harness.set_timing(1, 0, 6), GuardError::ScopeLocked));
    assert!(refused_by(&harness.remove_timing(1), GuardError::ScopeLocked));

    harness.remove_mint_rule(USDC).unwrap();
    harness.set_timing(2, 0, 6).unwrap();

    harness.set_mint_rule(&cap(Address::default(), SOL)).unwrap();
    harness.set_timing(1, 0, 24).unwrap();
    harness.set_lock(ScopeLock::Frozen).unwrap();
    assert!(refused_by(&harness.set_mint_rule(&cap(Address::default(), HALF_SOL)), GuardError::ScopeLocked));
}

/// The cost of one single-rule step against a config that holds `count` mint rules.
#[test]
fn measure_a_single_rule_step_by_the_number_of_rules() {
    for count in [1, 8, 31] {
        let (mints, _) = rules_of(count);
        let mut harness = Harness::new(&mints, &[]).unwrap();
        let added = cap(Address::new_from_array([200; 32]), SOL);
        let units = guard_units(&harness.set_mint_rule(&added).unwrap());

        println!("MEASURE scope guard set_mint_rule over {count} rules: {} CU", units[0]);
    }
}

fn set_mint(harness: &Harness, rule: &MintRule) -> Instruction {
    harness.configure_instruction(&scope_guard::instruction::SetMintRule { rule: mint_args(rule) })
}

/// A step that lowers the cap is charged against the lower cap, under each lock that permits it.
#[test]
fn a_step_that_tightens_the_cap_is_charged_against_the_new_cap() {
    for (lock, delay_hours) in [(ScopeLock::Editable, 0), (ScopeLock::Editable, 24), (ScopeLock::NarrowOnly, 0)] {
        let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[]).unwrap();
        harness.put_in_force(delay_hours).unwrap();
        harness.set_lock(lock).unwrap();
        let lower = set_mint(&harness, &cap(Address::default(), SOL));

        assert!(refused_by(&harness.call_with(std::slice::from_ref(&lower), 2 * SOL), GuardError::SpendLimit));
        harness.call_with(&[lower], HALF_SOL).unwrap();
        assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::SpendLimit));
    }
}

/// A raise in a call is the raise that a transaction of its own could make: it applies at once on an
/// editable scope, and the lock refuses it otherwise.
#[test]
fn a_step_that_loosens_the_cap_follows_the_lock() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    harness.put_in_force(0).unwrap();
    let raise = set_mint(&harness, &cap(Address::default(), 3 * SOL));
    harness.call_with(&[raise], 2 * SOL).unwrap();

    for (lock, delay_hours) in [(ScopeLock::Editable, 24), (ScopeLock::NarrowOnly, 0)] {
        let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
        harness.put_in_force(delay_hours).unwrap();
        harness.set_lock(lock).unwrap();
        let raise = set_mint(&harness, &cap(Address::default(), 3 * SOL));

        assert!(refused_by(&harness.call_with(&[raise], HALF_SOL), GuardError::ScopeLocked));
    }
}

/// A flow whose first step lowers the cap and whose second step spends meets the lower cap.
#[test]
fn a_later_step_of_the_call_meets_a_cap_that_an_earlier_step_lowered() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[]).unwrap();
    harness.put_in_force(24).unwrap();
    let tracked = [harness.recipient];
    let head = harness.head(2, &tracked, 0).unwrap();
    let before = harness.before(&head, &[step(1, 1), step(2, 2)], &tracked);
    let lower = set_mint(&harness, &cap(Address::default(), SOL));
    let send = system_transfer(&harness.principal.pubkey(), &harness.recipient, 2 * SOL);
    let after = harness.after(&head, &tracked);

    assert!(refused_by(&harness.send(&[before, lower, send, after]), GuardError::SpendLimit));
}

/// Each single-rule step runs while the guard is in force under a loosening delay. A step that
/// narrows runs, and a step that widens is refused.
#[test]
fn each_single_rule_step_under_a_delay_narrows_only() {
    let rules = [cap(Address::default(), 2 * SOL), cap(USDC, 5)];
    let mut harness = Harness::new(&rules, &[timing(1, 0, 12)]).unwrap();
    harness.put_in_force(24).unwrap();

    let shorter_window = MintRule { window_seconds: PodU32::new(10), ..cap(Address::default(), 2 * SOL) };
    let percent = MintRule { mode: MintMode::Percent.into(), limit: PodU64::new(1), ..cap(USDC, 0) };
    for widening in [cap(Address::default(), 3 * SOL), shorter_window, percent] {
        assert!(refused_by(&harness.set_mint_rule(&widening), GuardError::ScopeLocked));
    }
    assert!(refused_by(&harness.set_unlisted(Unlisted::Unlimited), GuardError::ScopeLocked));
    assert!(refused_by(&harness.set_timing(1, 0, 6), GuardError::ScopeLocked));
    assert!(refused_by(&harness.remove_timing(1), GuardError::ScopeLocked));

    harness.set_mint_rule(&cap(Address::default(), SOL)).unwrap();
    harness.set_timing(1, 0, 24).unwrap();
    harness.set_timing(2, 60, 0).unwrap();
    harness.remove_mint_rule(USDC).unwrap();
    assert!(refused_by(&harness.set_mint_rule(&cap(USDC, 5)), GuardError::ScopeLocked));
}

/// Under `Unlimited`, the removal of a cap lets its mint lose any amount, so a lock refuses it.
#[test]
fn a_lock_refuses_the_removal_of_a_cap_under_unlimited() {
    let mut harness = Harness::new(&[], &[]).unwrap();
    harness.set_mint_rule(&cap(Address::default(), SOL)).unwrap();
    harness.set_mint_rule(&cap(USDC, 5)).unwrap();
    harness.set_lock(ScopeLock::NarrowOnly).unwrap();

    assert!(refused_by(&harness.remove_mint_rule(USDC), GuardError::ScopeLocked));
    harness.set_mint_rule(&cap(USDC, 4)).unwrap();
}

/// Only the scope authority signs a configure step.
#[test]
fn each_configure_step_needs_the_scope_authority() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let steps: Vec<Vec<u8>> = vec![
        anchor_lang::InstructionData::data(&scope_guard::instruction::SetMintRule { rule: mint_args(&cap(USDC, 1)) }),
        anchor_lang::InstructionData::data(&scope_guard::instruction::RemoveMintRule { mint: Address::default() }),
        anchor_lang::InstructionData::data(&scope_guard::instruction::SetUnlisted { unlisted: 1 }),
        anchor_lang::InstructionData::data(&scope_guard::instruction::SetTiming {
            args: InterfaceTimingArgs { interface: action(1), delay: 0, cooldown: 1 },
        }),
        anchor_lang::InstructionData::data(&scope_guard::instruction::RemoveTiming { interface: action(1) }),
    ];
    let stranger = Keypair::new();
    harness.svm.airdrop(&stranger.pubkey(), SOL).unwrap();

    for data in steps {
        let mut instruction = harness.configure_instruction(&scope_guard::instruction::SetUnlisted { unlisted: 0 });
        instruction.data = data;
        instruction.accounts[0].pubkey = stranger.pubkey();
        assert!(refused_by(&harness.send(&[instruction]), GuardError::NotScopeAuthority));
    }
}

/// The after hook refuses a config of another scope and a counter of another wallet.
#[test]
fn the_after_hook_refuses_the_config_of_another_scope_and_the_counter_of_another_wallet() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let other = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let head = harness.head(1, &[], 0).unwrap();
    let before = harness.before(&head, &[step(1, 1)], &[]);
    let foreign_config = config_address(&other.scope);
    let config = other.svm.get_account(&foreign_config).unwrap();
    harness.svm.set_account(foreign_config, config).unwrap();
    let foreign_counter = other.counter();
    let counter = other.svm.get_account(&foreign_counter).unwrap();
    harness.svm.set_account(foreign_counter, counter).unwrap();

    let mut with_config = harness.after(&head, &[]);
    with_config.accounts[2].pubkey = foreign_config;
    assert!(refused_by(&harness.send(&[before.clone(), with_config]), GuardError::WrongScope));

    let mut with_counter = harness.after(&head, &[]);
    with_counter.accounts[3].pubkey = foreign_counter;
    assert!(refused_by(&harness.send(&[before, with_counter]), GuardError::WrongScope));
}

/// A longer window carries the debt that the shorter window recorded, and it decays over the new
/// window.
#[test]
fn a_debt_carries_across_a_longer_window() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    harness.send_sol(SOL, 0).unwrap();
    let longer = MintRule { window_seconds: PodU32::new(40), ..cap(Address::default(), SOL) };
    harness.set_mint_rule(&longer).unwrap();

    harness.advance_seconds(20);
    assert!(refused_by(&harness.send_sol(HALF_SOL + 1, 0), GuardError::SpendLimit));
    harness.send_sol(HALF_SOL, 0).unwrap();
}

/// A config or a counter in the layout before the documents fails to load.
#[test]
fn a_config_or_counter_in_the_old_layout_is_refused() {
    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let old_config = [OLD_CONFIG_DISCRIMINATOR.as_slice(), &[0; 744]].concat();
    harness.svm.set_account(config_address(&harness.scope), account(scope_guard::ID, SOL, old_config)).unwrap();

    assert!(refused_with(&harness.send_sol(1, 0), "InvalidAccountData"));

    let mut harness = Harness::new(&[cap(Address::default(), SOL)], &[]).unwrap();
    let old_counter = [OLD_COUNTER_DISCRIMINATOR.as_slice(), &[0; 8152]].concat();
    harness.svm.set_account(harness.counter(), account(scope_guard::ID, SOL, old_counter)).unwrap();
    assert!(refused_with(&harness.send_sol(1, 0), "InvalidAccountData"));
}

/// The Anchor discriminator of `ConfigV1`, the config before the documents.
const OLD_CONFIG_DISCRIMINATOR: [u8; 8] = [0x54, 0xec, 0x0b, 0xdd, 0x03, 0x17, 0x2f, 0x08];
/// The Anchor discriminator of `CounterV1`.
const OLD_COUNTER_DISCRIMINATOR: [u8; 8] = [0x63, 0x2f, 0x09, 0x1b, 0x11, 0x04, 0xd2, 0x90];

/// A SOL cap pays every call's fees, so it is an amount of at least 0.01 SOL.
#[test]
fn a_sol_cap_below_the_floor_or_in_percent_is_refused() {
    let mut harness = Harness::new(&[], &[]).unwrap();
    let floor = scope_guard::state::MIN_SOL_CAP_LAMPORTS;
    let percent = MintRule { mode: MintMode::Percent.into(), limit: PodU64::new(10_000), ..cap(Address::default(), 0) };

    for low in [cap(Address::default(), 0), cap(Address::default(), floor - 1), percent] {
        assert!(refused_by(&harness.set_mint_rule(&low), GuardError::SolCapTooLow));
    }
    harness.set_mint_rule(&cap(Address::default(), floor)).unwrap();
}

/// The guard counts wrapped SOL as SOL, so a cap on the wrapped SOL mint would limit nothing.
#[test]
fn a_cap_on_wrapped_sol_is_refused() {
    let mut harness = Harness::new(&[], &[]).unwrap();

    assert!(refused_by(&harness.set_mint_rule(&cap(WRAPPED_SOL, SOL)), GuardError::WrappedSolCap));
}

/// A waiting scope change stays ready for 30 days at least, so a delay or a cooldown of 30 days could
/// miss its second run.
#[test]
fn a_delay_or_cooldown_of_30_days_is_refused() {
    let mut harness = Harness::new(&[], &[]).unwrap();
    let window = intents_spec::limits::GUARD_TIMING_LIMIT_SECONDS;

    assert!(refused_by(&harness.set_timing(1, window, 0), GuardError::TimingTooLong));
    assert!(refused_by(&harness.set_timing(1, 0, window), GuardError::TimingTooLong));
    harness.set_timing(1, window - 1, window - 1).unwrap();
}

#[test]
fn the_longest_delay_runs_after_its_schedule() {
    let window = intents_spec::limits::GUARD_TIMING_LIMIT_SECONDS;
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, window - 1, 0)]).unwrap();
    harness.schedule(1).unwrap();
    harness.advance_seconds(i64::from(window - 1));

    harness.send_sol(SOL, 0).unwrap();
}

/// A delay on `guard.schedule` would need a schedule to schedule, so the guard refuses it.
#[test]
fn a_delay_on_guard_schedule_is_refused() {
    let mut harness = Harness::new(&[], &[]).unwrap();
    let schedule = InterfaceRef { organization: "solana.org".into(), name: "guard.schedule".into(), major: 1 };
    let delayed = InterfaceTimingArgs { interface: schedule.clone(), delay: 60, cooldown: 0 };
    let cooled = InterfaceTimingArgs { interface: schedule, delay: 0, cooldown: 60 };

    let refused = harness.configure_with(&scope_guard::instruction::SetTiming { args: delayed });
    assert!(refused_by(&refused, GuardError::DelayedSchedule));
    harness.configure_with(&scope_guard::instruction::SetTiming { args: cooled }).unwrap();
}

/// A delay or a cooldown on `scope.removeGuard` can keep the guard for ever, so the guard refuses
/// both.
#[test]
fn a_timing_on_scope_remove_guard_is_refused() {
    let mut harness = Harness::new(&[], &[]).unwrap();
    let removal = InterfaceRef { organization: "solana.org".into(), name: "scope.removeGuard".into(), major: 1 };

    for (delay, cooldown) in [(60, 0), (0, 60)] {
        let args = InterfaceTimingArgs { interface: removal.clone(), delay, cooldown };
        let refused = harness.configure_with(&scope_guard::instruction::SetTiming { args });
        assert!(refused_by(&refused, GuardError::TimedGuardRemoval), "{delay} {cooldown}");
    }
}

/// A config that holds a timing on `scope.removeGuard` from before the rule still takes a write
/// that keeps it, and a narrow-only scope can remove it.
#[test]
fn a_stored_timing_on_scope_remove_guard_stays_or_goes() {
    let placeholder = timing(9, 60, 0);
    let mut harness = Harness::new(&[], &[placeholder]).unwrap();
    let config = config_address(&harness.scope);
    let mut account = harness.svm.get_account(&config).unwrap();
    let at = account.data.windows(32).position(|window| window == placeholder.interface).unwrap();
    account.data[at..at + 32].copy_from_slice(&intents_spec::registry::guard::REMOVE_GUARD_INTERFACE_KEY);
    harness.svm.set_account(config, account).unwrap();

    harness.set_mint_rule(&cap(USDC, 5)).unwrap();
    harness.set_lock(ScopeLock::NarrowOnly).unwrap();
    let removal = InterfaceRef { organization: "solana.org".into(), name: "scope.removeGuard".into(), major: 1 };
    let longer = InterfaceTimingArgs { interface: removal.clone(), delay: 120, cooldown: 0 };
    let refused = harness.configure_with(&scope_guard::instruction::SetTiming { args: longer });
    assert!(refused_by(&refused, GuardError::TimedGuardRemoval));
    harness.configure_with(&scope_guard::instruction::RemoveTiming { interface: removal }).unwrap();
}

/// A delay raised in the same second as a schedule starts at that second, so the schedule counts
/// and waits the whole raised delay.
#[test]
fn a_raise_in_the_second_of_a_schedule_makes_it_wait_the_raised_delay() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 10, 0)]).unwrap();
    harness.schedule(1).unwrap();
    harness.set_timing(1, 20, 0).unwrap();
    harness.advance_seconds(10);
    assert!(refused_by(&harness.send_sol(SOL, 0), GuardError::Delay));

    harness.advance_seconds(10);
    harness.send_sol(SOL, 0).unwrap();
}

/// A configure that sends the same delay again keeps the start of the delay, so a schedule made
/// after the raise still counts.
#[test]
fn the_same_delay_again_keeps_its_start() {
    let mut harness = Harness::new(&[cap(Address::default(), 3 * SOL)], &[timing(1, 10, 0)]).unwrap();
    harness.advance_seconds(1);
    harness.set_timing(1, 20, 0).unwrap();
    harness.advance_seconds(1);
    harness.schedule(1).unwrap();
    harness.advance_seconds(1);
    harness.set_timing(1, 20, 0).unwrap();
    harness.advance_seconds(20);

    harness.send_sol(SOL, 0).unwrap();
}

/// A counter of `MAX_SCHEDULES` entries still lets a cancel land and an undelayed action run, so an
/// action that no delay may hold, such as a defence, never waits on the cap.
#[test]
fn a_full_counter_still_cancels_and_runs_an_undelayed_action() {
    let mut harness = Harness::new(&[cap(Address::default(), 100 * SOL)], &[timing(1, 10, 0)]).unwrap();
    let most = u16::try_from(intents_spec::registry::guard::schedule::MAX_SCHEDULES).unwrap();
    for index in 0..most {
        harness.send(&[harness.schedule_action_instruction(harness.scope, numbered(index))]).unwrap();
    }

    let transfer = system_transfer(&harness.principal.pubkey(), &harness.recipient, SOL);
    harness.call(&[step(2, 1)], transfer, 0).unwrap();

    let data = anchor_lang::InstructionData::data(&scope_guard::instruction::Cancel { action: numbered(0) });
    let cancel = harness.cancel_instruction(EXECUTOR, harness.principal.pubkey(), data);
    harness.send(&[cancel]).unwrap();
}
