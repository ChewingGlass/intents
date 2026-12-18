use core::num::NonZeroU64;

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::Address;
use anchor_v2_testing::litesvm::{types::TransactionMetadata, LiteSVM};
use anchor_v2_testing::{Keypair, Signer};
use intents_check_call::check_call::{CheckCall, PdaSpan};
use intents_planner::Plan;
use intents_program_testing::{budget_instructions, definitions, fixture_program, prepare};
use intents_spec::chain::loader::LOADER;
use intents_spec::registry::vector_identity::{
    VectorIdentityTail, VectorScope, VECTOR_KEY_OFFSET, VECTOR_VERIFIER_OFFSET,
};
use intents_vector_text::passthrough::{ADVANCE, PASSTHROUGH};
use intents_vector_text::{
    vector_message_suffix, vector_relay_message, vector_rent_block, Cluster, MessageAge, MessageWindow,
    VectorTextError, VECTOR_ID,
};
use pinocchio::error::ProgramError;
use vector_signer::{NonceAccount, Options, Prepared, VectorAccount, VectorSigner};

use client::{CheckedSpan, Flow};

use crate::intents::{publish_intent, spec_address, Published};
use crate::svm::{failure, lamports, send, send_failure, svm, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount};

mod administration;
mod book_change;
mod cancel;
pub(crate) mod client;
mod envelope;
pub(crate) mod guard;
mod host;
pub(crate) mod mldsa44;
mod open_bunker;
pub(crate) mod own_scope;
mod pause;
mod relay;
mod relay_flow;
mod relay_outflow;
mod rent;
pub(crate) mod scope;
mod scope_changes;
mod scope_delay;
mod scope_guards;
mod signature;
mod text_length;

const VERIFIER: Address = text_ed25519::ID;
pub(crate) const MLDSA44_VERIFIER: Address = text_mldsa44::ID;
const SYSVAR: Address = pinocchio::sysvars::instructions::INSTRUCTIONS_ID;
const NOW: u64 = 1_798_000_000;
const BUDGET: intents_planner::Budget = intents_planner::Budget::MAXIMUM;
const TEST_BUILDER_NAMED_TWICE_TRANSFER: &str =
    include_str!("../../../../testing/test-builder/fixtures/test-builder-named-twice-transfer.json");
const TEST_BUILDER_UNSIGNED_TRANSFER: &str =
    include_str!("../../../../testing/test-builder/fixtures/test-builder-unsigned-transfer.json");

pub(crate) struct Setup {
    pub(crate) svm: LiteSVM,
    pub(crate) published: Published,
    pub(crate) wallet: VectorSigner<'static>,
    pub(crate) payer: Keypair,
    pub(crate) owner: Keypair,
    pub(crate) verifier: Address,
    pub(crate) pause: Address,
    pub(crate) recipient: Address,
    pub(crate) scope: Option<Address>,
    pub(crate) guard: Option<[Address; 4]>,
}

impl Setup {
    fn new(implementation: &'static str) -> Result<Self, Failure> {
        Self::for_definition(definitions::TOKEN_TRANSFER, implementation)
    }

    fn for_definition(interface: &'static str, implementation: &'static str) -> Result<Self, Failure> {
        let mut svm = svm()?;
        let published = publish_intent(&mut svm, interface, implementation, true)?;

        Self::around(svm, published)
    }

    /// A fixture whose scope defaults hold `rules`, not the localnet's rules.
    fn with_default_rules(
        interface: &'static str,
        implementation: &'static str,
        rules: &[&str],
    ) -> Result<Self, Failure> {
        let mut svm = svm()?;
        let published = publish_intent(&mut svm, interface, implementation, true)?;

        Self::around_with(svm, published, rules)
    }

    /// Adds the Vector programs and a wallet in its own scope to `svm`, which holds `published`.
    pub(crate) fn around(svm: LiteSVM, published: Published) -> Result<Self, Failure> {
        Self::around_with(svm, published, Cluster::Localnet.scope_default_rules())
    }

    fn around_with(mut svm: LiteSVM, published: Published, default_rules: &[&str]) -> Result<Self, Failure> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../text-ed25519");
        let vector = fixture_program(path, "vector.so").map_err(failure)?;
        let verifier = include_bytes!("../../../../target/deploy/text_ed25519.so");
        svm.add_program(VECTOR_ID, &vector).map_err(|error| failure(format!("{error:?}")))?;
        svm.add_program(VERIFIER, verifier).map_err(|error| failure(format!("{error:?}")))?;
        let payer = Keypair::new_from_array([0x85; 32]);
        let owner = open_owner();
        svm.airdrop(&payer.pubkey(), 5 * SOL).map_err(|error| failure(format!("{error:?}")))?;
        let identity = identity(owner.pubkey().as_ref(), VectorScope::Own, 0);
        let wallet = VectorSigner::new(VERIFIER, &identity, |_| Ok(Vec::new()));
        let pause = initialize_pause(&mut svm, &payer, &VERIFIER)?;
        let mut clock = svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp = i64::try_from(NOW).map_err(|error| failure(error.to_string()))?;
        svm.set_sysvar(&clock);
        own_scope::set_defaults(&mut svm, default_rules)?;
        send(&mut svm, &wallet.initialize(&payer.pubkey()), &[&payer])?;
        own_scope::create(&mut svm, &payer, &wallet.system_address())?;
        let recipient = Address::new_from_array([0x87; 32]);
        svm.airdrop(&recipient, SOL).map_err(|error| failure(format!("{error:?}")))?;

        Ok(Self {
            svm,
            published,
            wallet,
            payer,
            owner,
            verifier: VERIFIER,
            pause,
            recipient,
            scope: None,
            guard: None,
        })
    }

    /// The scope that governs the wallet: the shared scope that it names, or its own.
    pub(crate) fn scope_address(&self) -> Address {
        self.scope.unwrap_or_else(|| own_scope::address(&self.wallet.system_address()))
    }

    fn plan(&self, implementation: &str, from: Address, mint: Address, amount: u64) -> Result<Plan, Failure> {
        let recipient = self.recipient;
        let memo = if mint == Address::default() { "" } else { r#", "memo": null"# };
        let request = format!(
            r#"{{"spec":"intents@1","kind":"intent","interface":"chewing.glass/token.transfer@^1",
                "implementation":"chewing.glass/{implementation}@^1",
                "inputs":{{"from":"{from}","to":"{recipient}","mint":"{mint}","amount":"{amount}"{memo}}}}}"#
        );
        let documents = self.published.compile(&request, &self.payer.pubkey())?;

        prepare(&self.svm, &documents).map_err(|error| failure(format!("{error:?}")))
    }

    fn signed(&mut self, plan: &Plan, signer: Option<&Keypair>) -> Result<Vec<Instruction>, Failure> {
        self.signed_at(plan, signer, None)
    }

    fn signed_at(
        &mut self,
        plan: &Plan,
        signer: Option<&Keypair>,
        lane: Option<&Address>,
    ) -> Result<Vec<Instruction>, Failure> {
        let statement = self.prepare(plan, lane)?;
        let signature = signer.unwrap_or(&self.owner).sign_message(statement.text.as_bytes());

        statement.instructions(signature.as_ref(), None)
    }

    fn checked_span(&self, plan: &Plan, relay: bool) -> Result<CheckedSpan, Failure> {
        let [intent] = plan.intents.as_slice() else { return Err(failure("expected one intent".into())) };
        let vector = spec_address(&self.wallet.address());
        let system = spec_address(&self.wallet.system_address());
        let span =
            plan.transaction.instructions.get(intent.span.clone()).ok_or_else(|| failure("missing span".into()))?;
        let signer = if span.iter().all(|ix| ix.program == spec_address(&VECTOR_ID)) { vector } else { system };
        let paid_writes = [vector, system];
        let raised_writes = if relay { &paid_writes[..] } else { core::slice::from_ref(&vector) };
        let PdaSpan { check, end } =
            CheckCall::for_pda_span(plan, &intent.message_accounts, &[signer], raised_writes).map_err(failure)?;
        let window = MessageWindow::new(NOW, check.expires_at, NOW, MessageAge::DEFAULT)
            .map_err(|error| failure(format!("{error:?}")))?;
        let rent = match check.accounts.get(1).map(|meta| meta.address) == Some(system) {
            true => {
                let label = intent.labels.as_ref().and_then(|labels| labels.owner_label.as_deref());

                vector_rent_block(check.rent_cap_lamports, &system, label)
            }
            false => String::new(),
        };
        let registry_call = intents_message::solana_instruction(
            &check.instruction(intents_check_call::check_call::UncheckedOutputs::Refused),
        );
        let invocation = check.compact_passed_span().map_err(failure)?;

        let mut end = intents_message::solana_instruction(&end);
        if let Some(guard) = self.guard {
            guard::append_end_accounts(&mut end, span, raised_writes, guard, self.scope_address())?;
        }

        Ok(CheckedSpan {
            instructions: span.iter().map(intents_message::solana_instruction).collect(),
            invocation,
            check_accounts: registry_call.accounts,
            end,
            payment: None,
            text: format!("{}\n\n{rent}{}", intent.text, window.text()),
        })
    }

    /// One text for the plans, as an atomic flow.
    pub(crate) fn prepare_flow(&mut self, plans: &[Plan]) -> Result<TextTransaction, Failure> {
        self.prepare_flow_with_relay(plans, None)
    }

    /// [`Self::prepare_flow`] with the relay payment after the last step's `end_intent`.
    pub(crate) fn prepare_flow_with_relay(
        &mut self,
        plans: &[Plan],
        fee: Option<NonZeroU64>,
    ) -> Result<TextTransaction, Failure> {
        let last = plans.len().saturating_sub(1);
        let spans = plans
            .iter()
            .enumerate()
            .map(|(index, plan)| {
                let paid = fee.filter(|_| index == last);
                let mut span = self.checked_span(plan, paid.is_some())?;
                if let Some(amount) = paid {
                    let payment = span.relay_payment(self.wallet.system_address(), self.payer.pubkey(), amount);
                    span.payment = Some(payment.map_err(failure)?);
                }

                Ok(span)
            })
            .collect::<Result<Vec<_>, Failure>>()?;
        let vector = self.wallet.address();
        let payer = self.payer.pubkey();
        let nonce = main_nonce(&self.svm, &vector)?;
        let scope = self.scope_address();
        let mut approval = self.wallet.at(nonce);
        let flow = Flow::from_spans(&spans, &mut approval, &scope, &payer, NOW).map_err(failure)?;
        let before = budget_instructions(BUDGET);
        let options = Options { before: &before, after: &flow.after, valid_until: None };
        let prepared = vector_signer::prepare(&[approval], &payer, &flow.first, &options)
            .map_err(|error| failure(error.to_string()))?;

        let text = match fee {
            Some(amount) => vector_relay_message(&flow.text, Cluster::Localnet, &nonce, amount, spec_address(&payer))
                .ok_or_else(|| failure("missing validity window".into()))?,
            None => format!("{}{}", flow.text, vector_message_suffix(Cluster::Localnet, &nonce)),
        };

        Ok(TextTransaction {
            text,
            prepared,
            invocation: flow.invocation,
            fixed: [SYSVAR, self.pause, registry::ID, vector].map(|key| AccountMeta::new_readonly(key, false)),
            accounts: flow.check_accounts,
            scope,
            guard: self.guard,
        })
    }

    pub(crate) fn prepare(&mut self, plan: &Plan, lane: Option<&Address>) -> Result<TextTransaction, Failure> {
        self.prepare_with_relay(plan, lane, None)
    }

    pub(crate) fn prepare_with_relay(
        &mut self,
        plan: &Plan,
        lane: Option<&Address>,
        fee: Option<NonZeroU64>,
    ) -> Result<TextTransaction, Failure> {
        let span = self.checked_span(plan, fee.is_some())?;
        let mut inner = span.passthrough();
        if let Some(amount) = fee {
            inner.push(span.relay_payment(self.wallet.system_address(), self.payer.pubkey(), amount).map_err(failure)?);
        }

        self.prepare_checked(span, &inner, lane, fee)
    }

    fn prepare_checked(
        &mut self,
        span: CheckedSpan,
        inner: &[Instruction],
        lane: Option<&Address>,
        fee: Option<NonZeroU64>,
    ) -> Result<TextTransaction, Failure> {
        let vector = self.wallet.address();
        let nonce = main_nonce(&self.svm, &vector)?;
        let lane = lane.map(|address| lane_nonce(&self.svm, address)).transpose()?;
        let effective =
            lane.as_ref().map_or(nonce, |lane| solana_sha256_hasher::hashv(&[&lane.nonce, &nonce]).to_bytes());
        let before = budget_instructions(BUDGET);
        let payer = self.payer.pubkey();
        let mut approval = self.wallet.at(nonce);
        approval.nonce_account = lane.as_ref().map(|lane| (lane.address, lane.nonce));
        let options = Options { before: &before, ..Options::default() };
        let prepared =
            vector_signer::prepare(&[approval], &payer, inner, &options).map_err(|error| failure(error.to_string()))?;
        let lane_or_vector = lane.map_or(vector, |lane| lane.address);
        let fixed = [SYSVAR, self.pause, registry::ID, lane_or_vector].map(|key| AccountMeta::new_readonly(key, false));
        let text = if let Some(amount) = fee {
            vector_relay_message(&span.text, Cluster::Localnet, &effective, amount, spec_address(&payer))
                .ok_or_else(|| failure("missing validity window".into()))?
        } else {
            format!("{}{}", span.text, vector_message_suffix(Cluster::Localnet, &effective))
        };

        Ok(TextTransaction {
            text,
            prepared,
            invocation: span.invocation,
            fixed,
            accounts: span.check_accounts,
            scope: self.scope_address(),
            guard: self.guard,
        })
    }

    fn initialize_mldsa44(&mut self, key: &[u8]) -> Result<(), Failure> {
        let binary = include_bytes!("../../../../target/deploy/text_mldsa44.so");
        let verifier = MLDSA44_VERIFIER;
        self.svm.add_program(verifier, binary).map_err(|error| failure(format!("{error:?}")))?;
        self.pause = initialize_pause(&mut self.svm, &self.payer, &verifier)?;
        self.verifier = verifier;
        let identity = identity(key, VectorScope::Own, 0);
        let prepared_len = 20_544usize.saturating_add(text_mldsa44::PREPARED_KEY_PADDING.len());
        let identity_len =
            identity.len().checked_add(prepared_len).ok_or_else(|| failure("identity overflow".into()))?;
        self.wallet = VectorSigner::new(verifier, &identity, |_| Ok(Vec::new())).with_identity_len(identity_len);

        for initialize in self.wallet.initialize(&self.payer.pubkey()) {
            send(&mut self.svm, &[budget(), initialize], &[&self.payer])?;
        }

        self.scope = None;
        own_scope::create(&mut self.svm, &self.payer, &self.wallet.system_address())
    }
}

pub(crate) struct TextTransaction {
    pub(crate) text: String,
    prepared: Prepared,
    invocation: Vec<u8>,
    fixed: [AccountMeta; 4],
    accounts: Vec<AccountMeta>,
    scope: Address,
    guard: Option<[Address; 4]>,
}

impl TextTransaction {
    pub(crate) fn instructions(
        self,
        inline_signature: &[u8],
        buffer: Option<Address>,
    ) -> Result<Vec<Instruction>, Failure> {
        let body = [&NOW.to_le_bytes()[..], &[0, 0], &self.invocation, inline_signature].concat();
        let mut instructions = self.prepared.finish(&[body]).map_err(|error| failure(error.to_string()))?;
        let verify = instructions.get_mut(verify_position()).ok_or_else(|| failure("missing verify".into()))?;
        let buffer = buffer.map(|address| AccountMeta::new_readonly(address, false));
        let scope = AccountMeta::new_readonly(self.scope, false);
        let guard = self.guard.into_iter().flat_map(guard::metas);
        verify.accounts.extend(self.fixed.into_iter().chain(buffer).chain([scope]).chain(guard).chain(self.accounts));

        Ok(instructions)
    }
}

struct LaneNonce {
    address: Address,
    nonce: [u8; 32],
}

fn lane_nonce(svm: &LiteSVM, address: &Address) -> Result<LaneNonce, Failure> {
    let account = svm.get_account(address).ok_or_else(|| failure("missing nonce account".into()))?;
    let header = NonceAccount::load_unchecked(&account.data).map_err(|error| failure(format!("{error:?}")))?;

    Ok(LaneNonce { address: *address, nonce: header.nonce })
}

pub(crate) fn identity(key: &[u8], scope: VectorScope, index: u16) -> Vec<u8> {
    let tail = VectorIdentityTail { scope, index }.bytes();

    [key, &tail].concat()
}

/// The key of the wallet that every fixture starts with, which has its own scope.
pub(crate) fn open_owner() -> Keypair {
    Keypair::new_from_array([0x86; 32])
}

/// The address that signs for the wallet of `owner` in `scope` at index 0, before the wallet exists.
pub(crate) fn system_address(owner: &Keypair, scope: VectorScope) -> Address {
    VectorSigner::new(VERIFIER, &identity(owner.pubkey().as_ref(), scope, 0), |_| Ok(Vec::new())).system_address()
}

fn main_nonce(svm: &LiteSVM, vector: &Address) -> Result<[u8; 32], Failure> {
    let account = svm.get_account(vector).ok_or_else(|| failure("missing vector".into()))?;
    VectorAccount::load(&account.data).map(|header| header.nonce).map_err(|error| failure(format!("{error:?}")))
}

fn initialize_lane(setup: &mut Setup, lane: &Keypair) -> Result<Address, Failure> {
    let address = lane.pubkey();
    let rent = setup.svm.minimum_balance_for_rent_exemption(72);
    let account = solana_account::Account { lamports: rent, data: vec![0; 72], owner: VECTOR_ID, ..Default::default() };
    setup.svm.set_account(address, account).map_err(|error| failure(format!("{error:?}")))?;
    let init = vector_signer::create_initialize_nonce_instruction(&address, &setup.wallet.address());
    send(&mut setup.svm, &[init], &[&setup.payer, lane])?;

    Ok(address)
}

fn budget() -> Instruction {
    let program = intents_message::solana_address(intents_planner::COMPUTE_BUDGET_PROGRAM);
    let data = [&[2][..], &1_400_000u32.to_le_bytes()].concat();

    Instruction { program_id: program, accounts: Vec::new(), data }
}

pub(crate) fn verify_position() -> usize {
    budget_instructions(BUDGET).len()
}

/// The error of a transaction that fails at the Verify instruction with `error`.
pub(crate) fn verify_error(error: impl Into<anchor_lang::Error>) -> String {
    format!("InstructionError({}, {:?})", verify_position(), error.into())
}

/// The size of the transaction that sends `instructions`, from the Verify instruction on, as a v1
/// transaction, and the length of the Verify data.
pub(crate) struct Sizes {
    pub(crate) transaction: usize,
    pub(crate) verify_data: usize,
}

pub(crate) fn sizes(payer: &Keypair, instructions: &[Instruction]) -> Result<Sizes, String> {
    let instructions = instructions
        .iter()
        .skip(verify_position())
        .map(|ix| intents_planner::Instruction {
            program: spec_address(&ix.program_id),
            data: ix.data.clone(),
            accounts: ix
                .accounts
                .iter()
                .map(|meta| intents_planner::AccountMeta {
                    address: spec_address(&meta.pubkey),
                    role: intents_spec::AccountRole::new(meta.is_writable, meta.is_signer),
                })
                .collect(),
        })
        .collect();
    let transaction = intents_planner::Transaction {
        fee_payer: spec_address(&payer.pubkey()),
        instructions,
        budget: BUDGET,
        priority_fee_lamports: 0,
    };
    let verify_data = transaction.instructions.first().ok_or("missing verify")?.data.len();

    Ok(Sizes { transaction: intents_program_testing::v1_size(&transaction)?, verify_data })
}

#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
pub(crate) fn report(
    name: &str,
    payer: &Keypair,
    instructions: &[Instruction],
    sent: &TransactionMetadata,
) -> Result<(), String> {
    let Sizes { transaction, verify_data } = sizes(payer, instructions)?;
    println!(
        "{name}: {} CU, {transaction} bytes (v1), {verify_data} bytes of Verify data",
        sent.compute_units_consumed
    );

    Ok(())
}

fn initialize_pause(svm: &mut LiteSVM, payer: &Keypair, verifier: &Address) -> Result<Address, Failure> {
    let loader = Address::new_from_array(LOADER.0);
    let program_data = Address::find_program_address(&[verifier.as_ref()], &loader).0;
    let mut account = svm.get_account(&program_data).ok_or_else(|| failure("missing program data".into()))?;
    let Some([tag, authority @ ..]) = account.data.get_mut(12..45) else {
        return Err(failure("program data has no authority slot".into()));
    };
    *tag = 1;
    authority.copy_from_slice(payer.pubkey().as_ref());
    svm.set_account(program_data, account).map_err(|error| failure(format!("{error:?}")))?;
    let pause = Address::find_program_address(&[b"pause"], verifier).0;
    let data = [&[0x80], payer.pubkey().as_ref(), payer.pubkey().as_ref()].concat();
    let initialize = Instruction {
        program_id: *verifier,
        accounts: vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new_readonly(payer.pubkey(), true),
            AccountMeta::new_readonly(program_data, false),
            AccountMeta::new(pause, false),
            AccountMeta::new_readonly(Address::default(), false),
        ],
        data,
    };
    send(svm, &[initialize], &[payer])?;

    Ok(pause)
}

#[test]
fn vector_binary_matches_the_pinned_abi() {
    let setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let wallet = setup.svm.get_account(&setup.wallet.address()).unwrap();

    assert_eq!(VECTOR_ID.to_string(), "vectorcLBXJ2TuoKuUygkEi6FWqvBnbHDEDWoYamfjV");
    assert_eq!([ADVANCE, PASSTHROUGH], [0, 1]);
    assert_eq!(wallet.owner, VECTOR_ID);
    assert_eq!(wallet.data.get(VECTOR_VERIFIER_OFFSET..96), Some(VERIFIER.as_ref()));
    assert_eq!(wallet.data.get(106..108), Some(&67u16.to_le_bytes()[..]));
    assert_eq!(wallet.data.get(VECTOR_KEY_OFFSET..144), Some(setup.owner.pubkey().as_ref()));
    assert_ne!(wallet.data.get(..32), Some(&[0; 32][..]));
}

#[test]
fn sends_sol_and_refuses_a_replay() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    let sent = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    report("Vector Ed25519 SOL transfer", &setup.payer, &transaction, &sent).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
    let failed = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

/// The builder names the wallet without the signer role in one instruction, and at a second entry
/// of the transfer that it signs. The passthrough signs each entry of the wallet, so the registry
/// accepts the build only when the builder states the signer role at each entry.
#[test]
fn a_built_span_signs_each_entry_of_the_wallet() {
    let mut setup = Setup::new(TEST_BUILDER_NAMED_TWICE_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("test-builder-named-twice-transfer", source, Address::default(), SOL).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
}

/// The builder names the wallet only without the signer role. The wallet is a signer input, so the
/// section and the registry give each of its entries the signer role, as the passthrough signs it.
#[test]
fn a_built_span_that_never_signs_the_wallet_runs() {
    let mut setup = Setup::new(TEST_BUILDER_UNSIGNED_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("test-builder-unsigned-transfer", source, Address::default(), SOL).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
}

/// The wallet is also the rent payer. The rent payer signs the intent, so its entries sign too.
#[test]
fn a_built_span_that_never_signs_the_rent_paying_wallet_runs() {
    let mut setup = Setup::new(TEST_BUILDER_UNSIGNED_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let recipient = setup.recipient;
    let request = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"chewing.glass/token.transfer@^1",
            "implementation":"chewing.glass/test-builder-unsigned-transfer@^1",
            "inputs":{{"from":"{source}","to":"{recipient}","mint":"{}","amount":"{SOL}"}}}}"#,
        Address::default()
    );
    let documents = setup.published.compile(&request, &setup.payer.pubkey()).unwrap().with_rent_payer(&source);
    let plan = prepare(&setup.svm, &documents).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
}

/// A static recipe that names the wallet as a readonly account in a note, then transfers from it.
const WITNESSED_TRANSFER: &str = r#"{
  "spec": "intents@1",
  "kind": "implementation",
  "id": "chewing.glass/witnessed-transfer",
  "version": "1.0.0",
  "cluster": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
  "implements": "chewing.glass/token.transfer@^1.1",
  "applies": [{ "value": "{inputs.mint}", "equals": "11111111111111111111111111111111" }, { "value": "{inputs.memo}", "present": false }],
  "message": "transfer {inputs.amount} SOL from {inputs.from} to {inputs.to}, and note {inputs.from}",
  "recipe": {
    "kind": "static",
    "accounts": [
      { "name": "from", "address": "{inputs.from}", "writable": true, "signer": true },
      { "name": "to", "address": "{inputs.to}", "writable": true },
      { "name": "witness", "address": "{inputs.from}" }
    ],
    "instructions": [
      { "program": "4nYmBfPS3y66obVLJzRpXZvnj7TjsrLykNj5CWGu4MyS", "accounts": ["witness"], "data": [{ "value": "6630d6f635ff82cb", "encoding": "hex" }] },
      {
        "program": "11111111111111111111111111111111",
        "accounts": ["from", "to"],
        "data": [{ "value": "02000000", "encoding": "hex" }, { "value": "{inputs.amount}", "encoding": "u64le" }]
      }
    ]
  }
}"#;

/// The passthrough signs each entry of the wallet, also the note's readonly entry that the static
/// recipe states without the signer role.
#[test]
fn a_static_span_that_names_the_wallet_without_the_signer_role_runs() {
    let mut setup = Setup::new(WITNESSED_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("witnessed-transfer", source, Address::default(), SOL).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

#[test]
fn each_flow_step_closes_the_scratch_account_inside_its_passthrough() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let wallet = setup.wallet.system_address();
    setup.svm.airdrop(&wallet, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", wallet, Address::default(), SOL).unwrap();
    let payer = setup.payer.pubkey();
    let statement = setup.prepare_flow(&[plan.clone(), plan]).unwrap();
    let signature = setup.owner.sign_message(statement.text.as_bytes());
    let transaction = statement.instructions(signature.as_ref(), None).unwrap();
    assert!(transaction.iter().all(|ix| ix.program_id != registry::ID));

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.recipient), 3 * SOL);
    let scratch = registry::state::scratch::scratch_address(&payer).unwrap().0;
    assert_eq!(lamports(&setup.svm, &scratch), 0);
}

#[test]
fn sends_usdc_with_the_system_wallet_as_the_authority() {
    let mut setup = Setup::new(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let owner = setup.wallet.system_address();
    let recipient = setup.recipient;
    let mint = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
    let source = associated_token_account(&owner, &mint);
    let destination = associated_token_account(&recipient, &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &owner, 5_000_000).unwrap();
    set_token_account(&mut setup.svm, &destination, &mint, &recipient, 0).unwrap();
    let plan = setup.plan("splToken.transfer", owner, mint, 1_000_000).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    let sent = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    report("Vector Ed25519 USDC transfer", &setup.payer, &transaction, &sent).unwrap();
    assert_eq!(token_amount(&setup.svm, &source), Some(4_000_000));
    assert_eq!(token_amount(&setup.svm, &destination), Some(1_000_000));
}

#[test]
fn a_vector_withdrawal_uses_the_vector_address() {
    let mut setup = Setup::new(include_str!(
        "../../../../../definitions/chewing.glass/implementations/vector/account/withdraw.json"
    ))
    .unwrap();
    let vector = setup.wallet.address();
    setup.svm.airdrop(&vector, 2 * SOL).unwrap();
    let starting_balance = lamports(&setup.svm, &vector);
    let plan = setup.plan("vector.account.withdraw", vector, Address::default(), SOL).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &vector), starting_balance - SOL);
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
}

#[test]
fn refuses_the_wrong_signing_address_and_a_mixed_span() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let vector = setup.wallet.address();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 2 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let instructions = setup.signed(&plan, None).unwrap();

    let mut wrong_address = instructions.clone();
    let passthrough =
        wrong_address.iter_mut().find(|ix| ix.program_id == VECTOR_ID && ix.data.starts_with(&[PASSTHROUGH])).unwrap();
    passthrough.data[2] = 0;
    let error = send(&mut setup.svm, &wrong_address, &[&setup.payer]).unwrap_err();
    assert_eq!(error.error, verify_error(ProgramError::InvalidInstructionData), "{error}");

    let mut mixed = instructions;
    let passthrough =
        mixed.iter_mut().find(|ix| ix.program_id == VECTOR_ID && ix.data.starts_with(&[PASSTHROUGH])).unwrap();
    passthrough.data[3] = 2;
    let withdraw = vector_signer::create_withdraw_instruction(&vector, &setup.recipient, 1);
    passthrough.data.extend([2, 9, 0]);
    passthrough.data.extend(withdraw.data);
    passthrough.accounts.push(AccountMeta::new_readonly(VECTOR_ID, false));
    passthrough.accounts.push(AccountMeta::new(vector, false));
    passthrough.accounts.push(AccountMeta::new(setup.recipient, false));
    let error = send(&mut setup.svm, &mixed, &[&setup.payer]).unwrap_err();
    assert_eq!(error.error, verify_error(ProgramError::InvalidInstructionData), "{error}");
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

#[test]
fn refuses_a_different_key_text_next_key_second_passthrough_and_missing_end() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    let mut other_text =
        setup.signed(&setup.plan("system.token.transfer", source, Address::default(), 2 * SOL).unwrap(), None).unwrap();
    use_signature(&transaction, &mut other_text).unwrap();

    let mut next = transaction.clone();
    next[verify_position()].data[0] = 1;

    let mut second = transaction.clone();
    second.push(
        transaction
            .iter()
            .find(|ix| ix.program_id == VECTOR_ID && ix.data.starts_with(&[PASSTHROUGH]))
            .unwrap()
            .clone(),
    );

    let mut different_call = transaction.clone();
    let passthrough =
        different_call.iter_mut().find(|ix| ix.program_id == VECTOR_ID && ix.data.starts_with(&[PASSTHROUGH])).unwrap();
    *passthrough.data.last_chunk_mut::<8>().unwrap() = (2 * SOL).to_le_bytes();

    let span = setup.checked_span(&plan, false).unwrap();
    let inner = span.instructions.clone();
    let no_end = setup.prepare_checked(span, &inner, None, None).unwrap();
    let signature = setup.owner.sign_message(no_end.text.as_bytes());
    let no_end = no_end.instructions(signature.as_ref(), None).unwrap();

    let other_key = setup.signed(&plan, Some(&Keypair::new())).unwrap();

    let wrong_signature = verify_error(VectorTextError::WrongSignature);
    let bad_data = verify_error(ProgramError::InvalidInstructionData);
    let cases = [
        (other_text, &wrong_signature),
        (next, &bad_data),
        (second, &bad_data),
        (different_call, &bad_data),
        (no_end, &bad_data),
        (other_key, &wrong_signature),
    ];
    for (rejected, error) in cases {
        let failed = send(&mut setup.svm, &rejected, &[&setup.payer]).unwrap_err();
        assert_eq!(&failed.error, error, "{failed}");
    }

    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);
}

pub(crate) fn use_signature(from: &[Instruction], to: &mut [Instruction]) -> Option<()> {
    let signature = from.get(verify_position())?.data.last_chunk::<64>()?;
    let target = to.get_mut(verify_position())?.data.last_chunk_mut::<64>()?;
    target.copy_from_slice(signature);

    Some(())
}

#[test]
fn a_paused_verifier_refuses_text_until_the_authority_resumes_it() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();
    let change = |state| Instruction {
        program_id: VERIFIER,
        accounts: vec![AccountMeta::new(setup.pause, false), AccountMeta::new_readonly(setup.payer.pubkey(), true)],
        data: vec![state],
    };

    send(&mut setup.svm, &[change(0x81)], &[&setup.payer]).unwrap();
    let failed = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::Paused), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);

    send(&mut setup.svm, &[change(0x82)], &[&setup.payer]).unwrap();
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

#[test]
fn advancing_the_main_nonce_invalidates_a_lane_text_in_a_new_transaction() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    let vector = setup.wallet.address();
    let address = initialize_lane(&mut setup, &Keypair::new()).unwrap();
    let other_lane = initialize_lane(&mut setup, &Keypair::new()).unwrap();
    let account = setup.svm.get_account(&address).unwrap();
    assert_eq!(account.data.get(32..64), Some(vector.as_ref()));
    assert_ne!(account.data.get(..32), Some(&[0; 32][..]));
    let created = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    assert_eq!(account.data.get(64..72), Some(&created.to_le_bytes()[..]));
    setup.svm.warp_to_slot(created.saturating_add(1));
    setup.svm.airdrop(&source, 4 * SOL).unwrap();

    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let original = setup.signed_at(&plan, None, Some(&address)).unwrap();
    let mut switched = setup.signed_at(&plan, None, Some(&other_lane)).unwrap();
    use_signature(&original, &mut switched).unwrap();
    let failed = send(&mut setup.svm, &switched, &[&setup.payer]).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");

    let main = setup.signed(&plan, None).unwrap();
    send(&mut setup.svm, &main, &[&setup.payer]).unwrap();

    let mut rebuilt = setup.signed_at(&plan, None, Some(&address)).unwrap();
    use_signature(&original, &mut rebuilt).unwrap();
    let failed = send(&mut setup.svm, &rebuilt, &[&setup.payer]).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);

    let fresh = setup.signed_at(&plan, None, Some(&address)).unwrap();
    send(&mut setup.svm, &fresh, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

#[test]
fn mldsa44_expands_its_key_and_checks_a_buffered_signature() {
    use fips204::ml_dsa_44;
    use fips204::traits::{KeyGen, SerDes, Signer as MlSigner};

    let (public, owner) = ml_dsa_44::KG::keygen_from_seed(&[7; 32]);
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    setup.initialize_mldsa44(&public.into_bytes()).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();
    let signature = owner.try_sign_with_seed(&[8; 32], statement.text.as_bytes(), &[]).unwrap();
    let wrong = owner.try_sign_with_seed(&[8; 32], b"another intent", &[]).unwrap();
    let buffer = open_buffer(&mut setup).unwrap();
    let transaction = statement.instructions(&[], Some(buffer)).unwrap();

    write_signature(&mut setup, buffer, &wrong).unwrap();
    let failed = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);

    write_signature(&mut setup, buffer, &signature).unwrap();
    let sent = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    report("Vector ML-DSA-44 SOL transfer", &setup.payer, &transaction, &sent).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);

    let close = buffer_instruction(&setup, buffer, vec![0x87]);
    send(&mut setup.svm, &[close], &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &buffer), 0);
}

pub(crate) fn open_buffer(setup: &mut Setup) -> Result<Address, Failure> {
    let writer = setup.payer.pubkey();
    let buffer = Address::find_program_address(&[b"signature", writer.as_ref()], &setup.verifier).0;
    let mut init = buffer_instruction(setup, buffer, vec![0x85]);
    init.accounts.push(AccountMeta::new_readonly(Address::default(), false));
    send(&mut setup.svm, &[init], &[&setup.payer])?;

    Ok(buffer)
}

pub(crate) fn write_signature(setup: &mut Setup, buffer: Address, signature: &[u8]) -> Result<(), Failure> {
    for (offset, piece) in (0u16..).step_by(800).zip(signature.chunks(800)) {
        let len = u32::try_from(piece.len()).map_err(|error| failure(error.to_string()))?;
        let data = [&[0x86][..], &offset.to_le_bytes(), &len.to_le_bytes(), piece].concat();
        let write = buffer_instruction(setup, buffer, data);
        send(&mut setup.svm, &[write], &[&setup.payer])?;
    }

    Ok(())
}

fn buffer_instruction(setup: &Setup, buffer: Address, data: Vec<u8>) -> Instruction {
    let accounts = vec![AccountMeta::new(setup.payer.pubkey(), true), AccountMeta::new(buffer, false)];

    Instruction { program_id: setup.verifier, accounts, data }
}
