//! A Vector wallet in LiteSVM. The owner signs a text, and the transaction is `[Verify] [Advance]
//! [Passthrough]`, which `intents_check_call::vector::VectorTransaction` builds from a plan.

use core::num::NonZeroU64;

use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::Address;
use anchor_v2_testing::litesvm::{types::TransactionMetadata, LiteSVM};
use anchor_v2_testing::{Keypair, Signer};
use intents_check_call::vector::{
    bind_message, SignatureSlot, VectorLane, VectorPrograms, VectorTerms, VectorTransaction, VectorWallet,
};
use intents_planner::{Plan, PlanRequest, Transaction};
use intents_program_testing::{budget_instructions, definitions, fixture_program, prepare_request, Documents};
use intents_spec::chain::loader::LOADER;
use intents_spec::registry::checks::BundleForm;
use intents_spec::AccountRole;
use intents_vector_text::identity::{VectorIdentityTail, VectorScope};
use intents_vector_text::passthrough::{ADVANCE, PASSTHROUGH};
use intents_vector_text::vector::IDENTITY_OFFSET;
use intents_vector_text::{Cluster, MessageAge, VectorTextError, VECTOR_ID};
use pinocchio::error::ProgramError;
use vector_signer::{VectorAccount, VectorSigner};

use crate::check_render::{rendered_text, RenderCall};
use crate::intents::{publish_intent, spec_address, Published};
use crate::svm::{failure, lamports, send, send_failure, svm, Failure, SOL};
use crate::token::{associated_token_account, set_mint, set_token_account, token_amount};

mod accounts;
mod administration;
mod book_change;
mod cancel;
mod envelope;
pub(crate) mod guard;
mod guard_actions;
pub(crate) mod guard_one_step;
mod host;
pub(crate) mod hosted_setup;
mod large_intents;
pub(crate) mod mldsa44;
mod open_bunker;
mod organizations;
pub(crate) mod own_scope;
mod pause;
mod relay;
mod relay_outflow;
mod rent;
pub(crate) mod scope;
mod scope_changes;
mod scope_delay;
mod scope_guards;
mod scope_property;
pub(crate) mod scope_restrictions;
pub(crate) mod scope_size;
mod scope_stories;
mod scope_story_settings;
mod signature;
mod stale_pool;
mod text_length;
mod versions;

const VERIFIER: Address = text_ed25519::ID;
pub(crate) const MLDSA44_VERIFIER: Address = text_mldsa44::ID;
pub(crate) const NOW: u64 = 1_798_000_000;
/// The limits of a Vector transaction. Its heap frame is the plan's, as the service keeps it.
const BUDGET: intents_planner::Budget = intents_planner::Budget::UNMEASURED;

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

        Ok(Self { svm, published, wallet, payer, owner, verifier: VERIFIER, pause, recipient, scope: None })
    }

    /// The scope that governs the wallet: the scope that its own scope follows, or its own.
    pub(crate) fn scope_address(&self) -> Address {
        self.scope.unwrap_or_else(|| own_scope::address(&self.wallet.system_address()))
    }

    /// The localnet Vector program and the verifier of this wallet.
    pub(crate) fn programs(&self) -> VectorPrograms {
        let local = VectorPrograms::for_cluster(Cluster::Localnet);

        match self.verifier == MLDSA44_VERIFIER {
            true => VectorPrograms { mldsa44: spec_address(&self.verifier), ..local },
            false => VectorPrograms { ed25519: spec_address(&self.verifier), ..local },
        }
    }

    pub(crate) fn intent(&self, implementation: &str, from: Address, mint: Address, amount: u64) -> String {
        let recipient = self.recipient;
        let memo = if mint == Address::default() { "" } else { r#", "memo": null"# };

        format!(
            r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/token.transfer@^1",
                "implementation":"solana.org/{implementation}@^1",
                "inputs":{{"from":"{from}","to":"{recipient}","mint":"{mint}","amount":"{amount}"{memo}}}}}"#
        )
    }

    fn plan(&self, implementation: &str, from: Address, mint: Address, amount: u64) -> Result<Plan, Failure> {
        self.paid_plan(implementation, from, mint, amount, None)
    }

    /// [`Self::plan`] in which the system wallet pays `relay_fee` to the fee payer.
    fn paid_plan(
        &self,
        implementation: &str,
        from: Address,
        mint: Address,
        amount: u64,
        relay_fee: Option<NonZeroU64>,
    ) -> Result<Plan, Failure> {
        let documents =
            self.published.compile(&self.intent(implementation, from, mint, amount), &self.payer.pubkey())?;

        self.planned(&[&documents], relay_fee)
    }

    /// The plan of `intents` as the wallet runs it: the system wallet is the principal and pays the
    /// rent, the text's window opens at `NOW`, and the system wallet pays `relay_fee` to the fee payer.
    pub(crate) fn planned(&self, intents: &[&Documents], relay_fee: Option<NonZeroU64>) -> Result<Plan, Failure> {
        self.planned_with(intents, PlanTerms { relay_fee, issued_at: NOW })
    }

    pub(crate) fn planned_with(&self, intents: &[&Documents], terms: PlanTerms) -> Result<Plan, Failure> {
        self.planned_with_rent_payer(intents, terms, &self.wallet.system_address())
    }

    /// [`Self::planned_with`] in which `rent_payer` pays the rent.
    pub(crate) fn planned_with_rent_payer(
        &self,
        intents: &[&Documents],
        terms: PlanTerms,
        rent_payer: &Address,
    ) -> Result<Plan, Failure> {
        self.planned_with_book(intents, terms, rent_payer, None)
    }

    /// [`Self::planned_with_rent_payer`] whose texts print the labels of `book`.
    pub(crate) fn planned_with_book(
        &self,
        intents: &[&Documents],
        terms: PlanTerms,
        rent_payer: &Address,
        book: Option<intents_spec::Address>,
    ) -> Result<Plan, Failure> {
        let first = intents.first().ok_or_else(|| failure("a plan needs an intent".into()))?;
        let system = spec_address(&self.wallet.system_address());
        let rent_payer = spec_address(rent_payer);
        let request = first.request();
        let request = PlanRequest {
            intents: intents.iter().map(|documents| documents.as_intent()).collect(),
            payers: intents_planner::Payers { rent: &rent_payer, ..request.payers },
            principal: Some(system),
            issued_at: terms.issued_at,
            relay_fee: terms.relay_fee,
            labels: book.or(request.labels),
            ..request
        };

        prepare_request(&self.svm, &request, Vec::new()).map_err(|error| failure(format!("{error:?}")))
    }

    /// What the transaction of `plan` costs under the owner's signature of its text. The transaction
    /// is bound to its heap request, so it is built again for each frame.
    pub(crate) fn cost_of(&self, plan: &Plan) -> Result<crate::cost::Cost, Failure> {
        let statement = self.prepare(plan, None)?;
        let signature = self.owner.sign_message(statement.text.as_bytes());
        let build = |heap_size| {
            let budget = intents_planner::Budget { heap_size, ..BUDGET };

            statement.instructions_under(signature.as_ref(), None, budget)
        };

        crate::cost::framed_cost(&self.svm, &[&self.payer], plan.transaction.budget.heap_size, build)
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

    /// The transaction of `plan` before the owner signs its text. A `runs: direct` intent runs its
    /// built instructions, and any other plan runs its `execute`. The window start and the relay fee
    /// are the plan's.
    pub(crate) fn prepare(&self, plan: &Plan, lane: Option<&Address>) -> Result<TextTransaction, Failure> {
        let vector = self.wallet.address();
        let account = self.svm.get_account(&vector).ok_or_else(|| failure("missing vector".into()))?;
        let programs = self.programs();
        let wallet = VectorWallet::read(programs, spec_address(&vector), spec_address(&account.owner), &account.data)
            .map_err(failure)?;
        let lane = lane.map(|address| self.lane(address)).transpose()?;
        let ExecuteTerms { issued_at, relay_fee } = ExecuteTerms::of(plan)?;
        let terms = VectorTerms {
            cluster: Cluster::Localnet,
            signature: SignatureSlot::Inline,
            issued_at,
            now: NOW,
            maximum_age: MessageAge::DEFAULT,
            relay_fee,
            lane,
        };
        let build = |terms: &VectorTerms| match plan.intents.iter().any(|intent| intent.direct.is_some()) {
            true => VectorTransaction::direct(plan, &wallet, terms),
            false => VectorTransaction::execute(plan, &wallet, terms),
        };
        let inline = build(&terms).map_err(|error| failure(error.into()))?;
        let writer = spec_address(&self.payer.pubkey());
        let buffered = (wallet.key.len() != 32)
            .then(|| build(&VectorTerms { signature: SignatureSlot::Buffer { writer }, ..terms }))
            .transpose()
            .map_err(|error| failure(error.into()))?;

        Ok(TextTransaction { text: inline.text.signed.clone(), inline, buffered, verifier: self.verifier })
    }

    pub(crate) fn lane(&self, address: &Address) -> Result<VectorLane, Failure> {
        let account = self.svm.get_account(address).ok_or_else(|| failure("missing nonce account".into()))?;
        let vector = spec_address(&self.wallet.address());

        VectorLane::read(self.programs(), spec_address(address), spec_address(&account.owner), &account.data, &vector)
            .map_err(failure)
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

/// The registry part of the owner's text is the text of `plan` under each value of `TextChecks`, with
/// the accounts of its `Verify`.
pub(crate) fn same_text_under_both_checks(
    setup: &mut Setup,
    plan: &Plan,
    statement: &TextTransaction,
) -> Result<(), Failure> {
    let verifier = spec_address(&statement.verifier);
    let instructions = &statement.inline.transaction.instructions;
    let verify = instructions.iter().find(|instruction| instruction.program == verifier);
    let execute = plan.transaction.instructions.first().ok_or_else(|| failure("no execute".into()))?;
    let call = RenderCall {
        principal: setup.wallet.system_address(),
        accounts: verify.ok_or_else(|| failure("no Verify".into()))?.accounts.iter().map(|meta| meta.address).collect(),
        calls: vec![execute],
        form: BundleForm::Steps,
    };

    let rendered = rendered_text(&mut setup.svm, &setup.payer, &call)?;
    assert_eq!(String::from_utf8_lossy(&rendered), statement.inline.text.registry);

    Ok(())
}

/// What a Vector plan states besides its intents.
#[derive(Clone, Copy)]
pub(crate) struct PlanTerms {
    pub(crate) relay_fee: Option<NonZeroU64>,
    pub(crate) issued_at: u64,
}

/// The window start and the relay fee of the plan's `execute`, or of its direct intent's `execute`.
struct ExecuteTerms {
    issued_at: u64,
    relay_fee: Option<NonZeroU64>,
}

impl ExecuteTerms {
    fn of(plan: &Plan) -> Result<Self, Failure> {
        let direct = plan.intents.iter().find_map(|intent| intent.direct.as_ref());
        let execute = direct.or(plan.transaction.instructions.first()).ok_or_else(|| failure("no execute".into()))?;
        let data =
            execute.data.strip_prefix(&intents_spec::EXECUTE[..]).ok_or_else(|| failure("not execute".into()))?;
        let args = intents_spec::invocation::execute_args::ExecuteArgsView::parse(data)
            .map_err(|error| failure(format!("{error:?}")))?;

        Ok(Self { issued_at: args.issued_at, relay_fee: args.relay_fee.and_then(NonZeroU64::new) })
    }
}

/// A plan's Vector transaction before the owner signs its text, with the signature inline and, for
/// an ML-DSA-44 owner, in the fee payer's signature buffer.
pub(crate) struct TextTransaction {
    pub(crate) text: String,
    pub(crate) inline: VectorTransaction,
    buffered: Option<VectorTransaction>,
    verifier: Address,
}

impl TextTransaction {
    /// The instructions with the owner's `inline_signature` in `Verify`, or with `buffer` named
    /// where the verifier reads the signature. With both, `Verify` holds both.
    pub(crate) fn instructions(
        self,
        inline_signature: &[u8],
        buffer: Option<Address>,
    ) -> Result<Vec<Instruction>, Failure> {
        let budget = intents_planner::Budget { heap_size: self.inline.transaction.budget.heap_size, ..BUDGET };

        self.instructions_under(inline_signature, buffer, budget)
    }

    /// [`Self::instructions`] under `budget`, which `Verify` binds into the message.
    pub(crate) fn instructions_under(
        &self,
        inline_signature: &[u8],
        buffer: Option<Address>,
        budget: intents_planner::Budget,
    ) -> Result<Vec<Instruction>, Failure> {
        let call = match buffer {
            None => &self.inline,
            Some(_) => self.buffered.as_ref().ok_or_else(|| failure("an Ed25519 signature is inline".into()))?,
        };
        if buffer.is_some_and(|address| buffer_of(call) != Some(spec_address(&address))) {
            return Err(failure("the buffer is not the fee payer's".into()));
        }

        let mut transaction = call.signed_transaction(inline_signature).map_err(failure)?;
        if buffer.is_some() {
            let verify = transaction.instructions.first_mut().ok_or_else(|| failure("missing Verify".into()))?;
            verify.data.extend_from_slice(inline_signature);
        }

        bound(Transaction { budget, ..transaction }, &self.verifier, &call.nonce)
    }
}

/// The signature buffer that `Verify` names after its nonce slot.
fn buffer_of(call: &VectorTransaction) -> Option<intents_spec::Address> {
    let verify = call.transaction.instructions.first()?;

    verify.accounts.get(4).map(|meta| meta.address)
}

/// The instructions that [`send`] lands for `transaction`: its budget, then its own instructions,
/// with `Verify` bound to the message that they make.
pub(crate) fn bound(
    transaction: Transaction,
    verifier: &Address,
    nonce: &[u8; 32],
) -> Result<Vec<Instruction>, Failure> {
    let budget = budget_instructions(transaction.budget);
    let instructions = budget.iter().map(intents_message::planner_instruction).chain(transaction.instructions.clone());
    let mut whole = Transaction { instructions: instructions.collect(), ..transaction };
    let compiled = Transaction { instructions: message_roles(&whole), ..whole.clone() };
    bind_message(&mut whole, &compiled, &spec_address(verifier), nonce).map_err(failure)?;

    Ok(whole.instructions.iter().map(intents_message::solana_instruction).collect())
}

/// Each account with the roles that the message gives it: the union of its roles, and both for the
/// fee payer.
fn message_roles(transaction: &Transaction) -> Vec<intents_planner::Instruction> {
    let metas = || transaction.instructions.iter().flat_map(|instruction| &instruction.accounts);
    let role = |address: &intents_spec::Address| match *address == transaction.fee_payer {
        true => AccountRole::WritableSigner,
        false => metas()
            .filter(|meta| meta.address == *address)
            .fold(AccountRole::Readonly, |role, meta| role.union(meta.role)),
    };
    let with_roles = |instruction: &intents_planner::Instruction| intents_planner::Instruction {
        accounts: instruction
            .accounts
            .iter()
            .map(|meta| intents_planner::AccountMeta { address: meta.address, role: role(&meta.address) })
            .collect(),
        ..instruction.clone()
    };

    transaction.instructions.iter().map(with_roles).collect()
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
    assert_eq!(wallet.data.get(64..96), Some(VERIFIER.as_ref()));
    assert_eq!(wallet.data.get(106..108), Some(&67u16.to_le_bytes()[..]));
    assert_eq!(wallet.data.get(IDENTITY_OFFSET..144), Some(setup.owner.pubkey().as_ref()));
    assert_ne!(wallet.data.get(..32), Some(&[0; 32][..]));
}

#[test]
fn sends_sol_and_refuses_a_replay() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();
    same_text_under_both_checks(&mut setup, &plan, &statement).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    let sent = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    report("Vector Ed25519 SOL transfer", &setup.payer, &transaction, &sent).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
    let failed = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

/// `system.token.transfer.memo` with a name of the recipient whose label is the memo. The registry
/// and the client print the label in quotes once, and the owner's text lands.
#[test]
fn a_name_from_a_string_input_prints_in_quotes_once() {
    let memo =
        include_str!("../../../../../definitions/solana.org/compiled/implementations/system/token/transfer/memo.json");
    let mut named: serde_json::Value = serde_json::from_str(memo).unwrap();
    named["names"] = serde_json::json!([{ "address": "{inputs.to}", "label": "{inputs.memo}" }]);
    let mut setup = Setup::new(Box::leak(named.to_string().into_boxed_str())).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let request = format!(
        r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/token.transfer@^1",
            "implementation":"solana.org/system.token.transfer.memo@^1",
            "inputs":{{"from":"{source}","to":"{}","mint":"{}","amount":"{SOL}","memo":"my vaulx"}}}}"#,
        setup.recipient,
        Address::default(),
    );
    let documents = setup.published.compile(&request, &setup.payer.pubkey()).unwrap();
    let plan = setup.planned(&[&documents], None).unwrap();
    let statement = setup.prepare(&plan, None).unwrap();

    let named = format!("to {} (\"my vaulx\") with memo \"my vaulx\"", setup.recipient);
    assert!(statement.text.contains(&named), "{}", statement.text);
    same_text_under_both_checks(&mut setup, &plan, &statement).unwrap();

    let transaction = setup.signed(&plan, None).unwrap();
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL);
}

/// `token.transfer` whose memo changes no value, and `system.token.transfer.memo` with a message
/// that does not print the memo and a name of the recipient whose label is `label`.
#[allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "the fixture panics like the test that calls it")]
fn named_transfer(label: &str) -> Setup {
    let memo =
        include_str!("../../../../../definitions/solana.org/compiled/implementations/system/token/transfer/memo.json");
    let mut interface: serde_json::Value = serde_json::from_str(definitions::TOKEN_TRANSFER).unwrap();
    let inputs = interface["inputs"].as_array_mut().unwrap();
    let memo_input = inputs.iter_mut().find(|input| input["name"] == "memo").unwrap();
    memo_input["affects"] = false.into();
    let mut implementation: serde_json::Value = serde_json::from_str(memo).unwrap();
    implementation["message"] = "transfer {inputs.amount} SOL from {inputs.from} to {inputs.to}".into();
    implementation["names"] = serde_json::json!([{ "address": "{inputs.to}", "label": label }]);
    let leak = |value: serde_json::Value| -> &'static str { Box::leak(value.to_string().into_boxed_str()) };

    Setup::for_definition(leak(interface), leak(implementation)).unwrap()
}

/// A name whose label renders to no label prints no name. The planner and the registry print the
/// recipient's address bare, and the owner's text lands: a label from a memo that a signer must not
/// read, and a label that holds an address, which no label can hold.
#[test]
fn a_name_whose_label_is_no_label_is_dropped_on_both_sides() {
    for (label, memo) in [("{inputs.memo}", "pay \u{0410}lice"), ("{inputs.from}", "plain")] {
        let mut setup = named_transfer(label);
        let source = setup.wallet.system_address();
        setup.svm.airdrop(&source, 3 * SOL).unwrap();
        let request = format!(
            r#"{{"spec":"intents@1","kind":"intent","interface":"solana.org/token.transfer@^1",
                "implementation":"solana.org/system.token.transfer.memo@^1",
                "inputs":{{"from":"{source}","to":"{}","mint":"{}","amount":"{SOL}","memo":"{memo}"}}}}"#,
            setup.recipient,
            Address::default(),
        );
        let documents = setup.published.compile(&request, &setup.payer.pubkey()).unwrap();
        let plan = setup.planned(&[&documents], None).unwrap();
        let statement = setup.prepare(&plan, None).unwrap();

        let bare = format!("to {}\n", setup.recipient);
        assert!(statement.text.contains(&bare) && !statement.text.contains(" ("), "{label}: {}", statement.text);
        same_text_under_both_checks(&mut setup, &plan, &statement).unwrap();

        let transaction = setup.signed(&plan, None).unwrap();
        send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
        assert_eq!(lamports(&setup.svm, &setup.recipient), 2 * SOL, "{label}");
    }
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
    let statement = setup.prepare(&plan, None).unwrap();
    same_text_under_both_checks(&mut setup, &plan, &statement).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();

    let sent = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    report("Vector Ed25519 USDC transfer", &setup.payer, &transaction, &sent).unwrap();
    assert_eq!(token_amount(&setup.svm, &source), Some(4_000_000));
    assert_eq!(token_amount(&setup.svm, &destination), Some(1_000_000));
}

/// What a Vector wallet's withdrawal costs, which runs as a direct op.
pub(crate) fn pinned_direct_op_cost() -> Result<crate::cost::Cost, Failure> {
    let mut setup = Setup::new(include_str!(
        "../../../../../definitions/solana.org/compiled/implementations/vector/account/withdraw.json"
    ))?;
    let vector = setup.wallet.address();
    setup.svm.airdrop(&vector, 2 * SOL).map_err(|error| failure(format!("{error:?}")))?;
    let plan = setup.plan("vector.account.withdraw", vector, Address::default(), SOL)?;

    setup.cost_of(&plan)
}

/// A Vector transaction lands in the heap frame of its plan, and `Verify` binds the message that
/// requests it. A plan in the default frame requests none.
#[test]
fn a_vector_transaction_lands_in_the_heap_frame_of_its_plan() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let system = setup.wallet.system_address();
    setup.svm.airdrop(&system, 5 * SOL).unwrap();
    let heap_requests = |instructions: &[Instruction]| -> Vec<Vec<u8>> {
        let compute_budget = intents_message::solana_address(intents_planner::COMPUTE_BUDGET_PROGRAM);
        let requests = instructions.iter().filter(|instruction| instruction.program_id == compute_budget);

        requests.filter(|request| request.data.first() == Some(&1)).map(|request| request.data.clone()).collect()
    };

    let plan = setup.plan("system.token.transfer", system, Address::default(), SOL).unwrap();
    assert!(!plan.transaction.budget.requests_larger_heap());
    let transaction = setup.signed(&plan, None).unwrap();
    assert!(heap_requests(&transaction).is_empty());
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();

    let mut larger = setup.plan("system.token.transfer", system, Address::default(), SOL).unwrap();
    larger.transaction.budget.heap_size = 64 * 1024;
    let transaction = setup.signed(&larger, None).unwrap();
    assert_eq!(heap_requests(&transaction), [[&[1][..], &(64u32 * 1024).to_le_bytes()].concat()]);
    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
}

#[test]
fn a_vector_withdrawal_uses_the_vector_address() {
    let mut setup = Setup::new(include_str!(
        "../../../../../definitions/solana.org/compiled/implementations/vector/account/withdraw.json"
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

/// The owner's signature covers the text, the verifier reads only the `Verify` that comes first, and
/// one text runs one `Passthrough`.
#[test]
fn refuses_a_different_key_text_next_key_or_second_passthrough() {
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
    second.push(passthrough_of(&transaction).unwrap().clone());

    let other_key = setup.signed(&plan, Some(&Keypair::new())).unwrap();

    let wrong_signature = verify_error(VectorTextError::WrongSignature);
    let bad_data = verify_error(ProgramError::InvalidInstructionData);
    let cases = [(other_text, &wrong_signature), (next, &bad_data), (second, &bad_data), (other_key, &wrong_signature)];
    for (rejected, error) in cases {
        let failed = send(&mut setup.svm, &rejected, &[&setup.payer]).unwrap_err();
        assert_eq!(&failed.error, error, "{failed}");
    }

    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);
}

/// The `Passthrough` of a signed transaction.
pub(crate) fn passthrough_of(instructions: &[Instruction]) -> Option<&Instruction> {
    instructions.iter().find(|ix| ix.program_id == VECTOR_ID && ix.data.starts_with(&[PASSTHROUGH]))
}

/// The verifier passes the `execute` that the `Passthrough` runs to `check_render_v1`, so a text
/// of one transfer cannot run the `execute` of another.
#[test]
fn a_passthrough_with_another_execute_than_the_text_fails() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let larger = setup.plan("system.token.transfer", source, Address::default(), 2 * SOL).unwrap();
    let mut transaction = setup.signed(&plan, None).unwrap();
    let other = setup.signed(&larger, None).unwrap();

    let position = transaction.iter().position(|ix| Some(ix) == passthrough_of(&transaction)).unwrap();
    transaction[position] = passthrough_of(&other).unwrap().clone();
    let failed = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();

    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);
}

/// The error of a transaction that fails at the `Passthrough` after the Verify with `error`.
fn passthrough_error(error: impl Into<anchor_lang::Error>) -> String {
    format!("InstructionError({}, {:?})", verify_position().saturating_add(2), error.into())
}

/// `plan` with `account` in place of `replaced` in its `execute`, as a relayer could build it.
fn with_account(plan: &Plan, replaced: &Address, account: &Address) -> Plan {
    let mut changed = plan.clone();
    let metas = changed.transaction.instructions.iter_mut().flat_map(|instruction| instruction.accounts.iter_mut());
    metas.filter(|meta| meta.address == spec_address(replaced)).for_each(|meta| meta.address = spec_address(account));

    changed
}

/// The verifier leaves the derivation of each account to the `execute` that the `Passthrough` runs.
/// No text prints an account of the table, so an `execute` whose recipient account is not the
/// derived one passes the Verify of the owner's text, and fails in that `execute`.
#[test]
fn an_execute_with_another_account_than_the_derived_one_fails_in_execute() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let other = Keypair::new().pubkey();
    let transaction = setup.signed(&with_account(&plan, &setup.recipient, &other), None).unwrap();

    let failed = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();

    assert_eq!(failed.error, passthrough_error(registry::RegistryError::WrongRecipeAccount), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);
}

/// The text reads the decimals of the mint from the account at the mint's address, which the tail
/// passes for the text. Another account at the mint's place of the table does not change the text,
/// and the `execute` refuses it.
#[test]
fn an_execute_with_another_account_than_the_mint_fails_in_execute() {
    let mut setup = Setup::new(definitions::SPL_TOKEN_TRANSFER).unwrap();
    let owner = setup.wallet.system_address();
    let mint = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
    let source = associated_token_account(&owner, &mint);
    let destination = associated_token_account(&setup.recipient, &mint);
    set_mint(&mut setup.svm, &mint, 6).unwrap();
    set_token_account(&mut setup.svm, &source, &mint, &owner, 5_000_000).unwrap();
    set_token_account(&mut setup.svm, &destination, &mint, &setup.recipient, 0).unwrap();
    let plan = setup.plan("splToken.transfer", owner, mint, 1_000_000).unwrap();
    let other = Keypair::new_from_array([0x55; 32]).pubkey();
    set_mint(&mut setup.svm, &other, 6).unwrap();
    let transaction = setup.signed(&with_account(&plan, &mint, &other), None).unwrap();

    let failed = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();

    assert_eq!(failed.error, passthrough_error(registry::RegistryError::WrongRecipeAccount), "{failed}");
    assert_eq!(token_amount(&setup.svm, &source), Some(5_000_000));
}

/// The text of a direct op signs its built instructions. A `Passthrough` that runs the `execute`
/// of the same intent in their place does not pass the `Verify` of that text, also when the tail
/// names every account of the `execute`.
#[test]
fn a_text_for_check_direct_cannot_run_through_execute() {
    let mut setup = Setup::new(include_str!(
        "../../../../../definitions/solana.org/compiled/implementations/vector/account/withdraw.json"
    ))
    .unwrap();
    let vector = setup.wallet.address();
    setup.svm.airdrop(&vector, 2 * SOL).unwrap();
    let before = lamports(&setup.svm, &vector);
    let plan = setup.plan("vector.account.withdraw", vector, Address::default(), SOL).unwrap();
    let execute = plan.intents[0].direct.clone().unwrap();
    let direct = setup.prepare(&plan, None).unwrap();
    let signature = setup.owner.sign_message(direct.text.as_bytes());
    let mut instructions = direct.instructions(signature.as_ref(), None).unwrap();

    let position = instructions.iter().position(|ix| Some(ix) == passthrough_of(&instructions)).unwrap();
    instructions[position] = system_passthrough(&setup, &execute).unwrap();
    let verify = &mut instructions[verify_position()];
    for meta in &execute.accounts {
        let address = intents_message::solana_address(meta.address);
        if !verify.accounts.iter().any(|known| known.pubkey == address) {
            verify.accounts.push(AccountMeta::new_readonly(address, false));
        }
    }

    let failed = send(&mut setup.svm, &instructions, &[&setup.payer]).unwrap_err();

    assert_eq!(failed.error, verify_error(ProgramError::InvalidInstructionData), "{failed}");
    assert_eq!(lamports(&setup.svm, &vector), before);
}

/// A `Passthrough` that runs `call` as the system wallet. Vector signs for the wallet's addresses,
/// so their signer flags are cleared.
fn system_passthrough(setup: &Setup, call: &intents_planner::Instruction) -> Result<Instruction, Failure> {
    let wallet = [setup.wallet.address(), setup.wallet.system_address()];
    let data_len = u16::try_from(call.data.len()).map_err(|error| failure(error.to_string()))?;
    let count = u8::try_from(call.accounts.len()).map_err(|error| failure(error.to_string()))?;
    let data = [&[PASSTHROUGH, 1, 1, 1, count][..], &data_len.to_le_bytes(), &call.data].concat();
    let unsigned = |meta: &intents_planner::AccountMeta| {
        let address = intents_message::solana_address(meta.address);
        let signer = meta.role.signer() && !wallet.contains(&address);

        AccountMeta { pubkey: address, is_signer: signer, is_writable: meta.role.writable() }
    };
    let accounts = [
        AccountMeta::new_readonly(pinocchio::sysvars::instructions::INSTRUCTIONS_ID, false),
        AccountMeta::new(setup.wallet.address(), false),
        AccountMeta::new_readonly(registry::ID, false),
    ];

    Ok(Instruction {
        program_id: VECTOR_ID,
        accounts: accounts.into_iter().chain(call.accounts.iter().map(unsigned)).collect(),
        data,
    })
}

/// `Verify` names every account readonly, and the verifier passes its tail to the registry check
/// readonly. The tail holds the writable accounts of `execute` and the accounts that only the text
/// reads, and the transfer lands. The id line comes from the document, so no organization is passed.
#[test]
fn the_verifier_forwards_its_tail_readonly() {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).unwrap();
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL).unwrap();
    let transaction = setup.signed(&plan, None).unwrap();
    let verify = &transaction[verify_position()];

    assert!(verify.accounts.iter().all(|meta| !meta.is_writable && !meta.is_signer));
    let tail: Vec<Address> = verify.accounts.iter().map(|meta| meta.pubkey).collect();
    for address in [setup.payer.pubkey(), source, setup.recipient] {
        assert!(tail.contains(&address), "{address}");
    }

    assert!(!tail.contains(&setup.published.organization.address));

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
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
