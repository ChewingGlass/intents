//! What the principal's scope and guards say of an input that reads a landed output. The first step
//! pays `from` at least a minimum, and the second step sends what `from` gained.
#![allow(clippy::unwrap_used, reason = "the fixtures panic like the tests that call them")]

use anchor_lang::solana_program::instruction::{AccountMeta as SolanaMeta, Instruction as SolanaInstruction};
use anchor_lang::Address;
use anchor_v2_testing::Signer;
use bytemuck::bytes_of;
use intents_planner::{AccountMeta, Instruction, Plan};
use intents_program_testing::definitions;
use intents_registry_client::own_scope_address;
use intents_spec::invocation::execute_args::ChainedInputV1;
use intents_spec::registry::scope::Scope;
use intents_spec::AccountRole;
use registry::{NarrowScopeArgs, RegistryError, ScopeEntryArgs, ScopeReplacement};
use scope_guard::GuardError;
use solana_sha256_hasher::{hash, hashv};

use crate::chained::{with_chain, with_zero, AMOUNT_OF_FIRST, EARN, EARN_REMOTELY};
use crate::client::system_program;
use crate::execute::{enforce, BundleTerms, TestStep, Transfer};
use crate::fixture::Organization;
use crate::guard_hooks::{refused_by, Guarded};
use crate::intents::{publish_pair, spec_address, system_transfer, Published};
use crate::svm::{lamports, send, Failure, SOL};
use crate::vector::guard::cap;
use crate::vector::own_scope;
use crate::vector::scope::capped;

const MINIMUM: u64 = 10_000_000;
const GAIN: u64 = 20_000_000;
const DELAY_SECONDS: u32 = 60;
const SOURCE_ONLY: &str = "interface:chewing.glass/test.earn@^1";
const TRANSFER_ONLY: &str = "interface:chewing.glass/token.transfer@^1";

pub fn publish_source(setup: &mut Transfer) -> Published {
    publish_beside(setup, EARN, EARN_REMOTELY)
}

/// Publishes a pair of documents in the organization of the documents of `setup`.
pub fn publish_beside(setup: &mut Transfer, interface: &'static str, implementation: &'static str) -> Published {
    let published = &setup.published.organization;
    let organization = Organization {
        name: published.name.clone(),
        address: published.address,
        authority: published.authority.insecure_clone(),
    };

    publish_pair(&mut setup.svm, organization, interface, implementation, true).unwrap()
}

/// The step where `payer` pays `from` [`GAIN`], at least `minimum`.
pub fn source_step(setup: &Transfer, source: &Published, payer: &Address, minimum: u64) -> TestStep {
    let owner = setup.from.pubkey();
    let text = format!(
        r#"{{ "spec": "intents@1", "kind": "intent", "interface": "chewing.glass/test.earn@^1",
              "implementation": "chewing.glass/test-remote-earn@^1",
              "inputs": {{ "payer": "{payer}", "owner": "{owner}", "other": "{}", "mint": "{}",
                "amount": "{SOL}", "minOut": "{minimum}" }} }}"#,
        setup.to.pubkey(),
        system_program(),
    );

    supplied_step(setup, source, &text, vec![system_transfer(payer, &owner, GAIN)])
}

/// The step of the intent `text` of `published`, with `built` as its supplied instructions.
pub fn supplied_step(setup: &Transfer, published: &Published, text: &str, built: Vec<Instruction>) -> TestStep {
    let accounts = &published.accounts;

    TestStep {
        fixed: [
            accounts.interface_index,
            accounts.implementation_index,
            accounts.interface_version,
            accounts.implementation_version,
        ],
        documents: published.compile(text, &setup.fee_payer.pubkey()).unwrap(),
        built,
        extra_accounts: Vec::new(),
        rent_cap: u64::MAX,
        supplied: true,
        message_accounts: Vec::new(),
        program_data: Vec::new(),
    }
}

/// The source step, then a transfer of its output. The source's payer is a principal too, so its
/// scope account is among the accounts.
fn chain(setup: &Transfer, source: TestStep, mut terms: BundleTerms) -> Plan {
    let payer_scope = own_scope_address(&spec_address(&setup.fee_payer.pubkey())).unwrap();
    terms.accounts.push(AccountMeta { address: payer_scope, role: AccountRole::Readonly });
    let transfer = setup.step("system.token.transfer", &system_program(), MINIMUM).unwrap();
    let plan = setup.bundle_with(&[source, transfer], &terms).unwrap();

    with_chain(&plan, 1, &[AMOUNT_OF_FIRST]).unwrap()
}

/// Replaces the entry of [`TRANSFER_ONLY`] in `from`'s own scope with `new_entry`.
fn replace_transfer_entry(setup: &mut Transfer, new_entry: ScopeEntryArgs) {
    let authority = setup.from.pubkey();
    let scope = own_scope::address(&authority);
    let data = setup.svm.get_account(&scope).unwrap().data;
    let entries = Scope::parse(&data).unwrap().entries;
    let replaced = entries.iter().find(|entry| entry.rule().unwrap() == TRANSFER_ONLY).unwrap();
    let entry_hash = hash(bytes_of(replaced)).to_bytes();
    let args = NarrowScopeArgs { remove: Vec::new(), replace: vec![ScopeReplacement { entry_hash, new_entry }] };
    let narrow = SolanaInstruction {
        program_id: registry::ID,
        accounts: vec![
            SolanaMeta::new(scope, false),
            SolanaMeta::new(authority, true),
            SolanaMeta::new_readonly(system_program(), false),
            SolanaMeta::new(own_scope::pending(&scope), false),
            SolanaMeta::new_readonly(setup.published.accounts.interface_version, false),
        ],
        data: anchor_lang::InstructionData::data(&registry::instruction::UpdateScope {
            update: registry::ScopeUpdate::Narrow(args),
        }),
    };

    send(&mut setup.svm, &[narrow], &[&setup.from]).unwrap();
}

/// The limit is above the gain, which the scope does not know before the source runs.
#[test]
fn a_scope_limit_refuses_a_chained_input() {
    let mut setup = Transfer::new(definitions::SYSTEM_TRANSFER).unwrap();
    let source = publish_source(&mut setup);
    own_scope::set_defaults(&mut setup.svm, &[SOURCE_ONLY, TRANSFER_ONLY]).unwrap();
    own_scope::create(&mut setup.svm, &setup.fee_payer, &setup.from.pubkey()).unwrap();
    enforce(&mut setup.svm, &setup.from).unwrap();
    let run = |setup: &mut Transfer| {
        setup.svm.expire_blockhash();
        let plan =
            chain(setup, source_step(setup, &source, &setup.fee_payer.pubkey(), MINIMUM), BundleTerms::default());

        setup.send(&plan)
    };

    run(&mut setup).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to.pubkey()), GAIN);

    replace_transfer_entry(&mut setup, capped(SOL));
    let unchained = setup.step("system.token.transfer", &system_program(), MINIMUM).unwrap();
    setup.send(&setup.bundle(&[unchained]).unwrap()).unwrap();
    let failed = run(&mut setup).unwrap_err();
    assert!(failed.is(RegistryError::OutOfScope), "{failed}");
}

/// A `from` whose guard delays `token.transfer`, and the documents of the source.
struct Delayed {
    guarded: Guarded,
    source: Published,
}

impl Delayed {
    fn new() -> Self {
        let mut guarded = Guarded::with_delay(&[cap(Address::default(), SOL)], Some(DELAY_SECONDS));
        let source = publish_source(&mut guarded.setup);

        Self { guarded, source }
    }

    /// Schedules `digest` as `from`, then waits for the delay.
    fn schedule(&mut self, digest: [u8; 32]) {
        let setup = &mut self.guarded.setup;
        let schedule = SolanaInstruction {
            program_id: scope_guard::ID,
            accounts: vec![
                SolanaMeta::new_readonly(setup.from.pubkey(), true),
                SolanaMeta::new_readonly(self.guarded.scope, false),
                SolanaMeta::new(self.guarded.counter, false),
            ],
            data: anchor_lang::InstructionData::data(&scope_guard::instruction::Schedule {
                args: scope_guard::instructions::ScheduleArgs { digest, window_seconds: None },
            }),
        };
        send(&mut setup.svm, &[schedule], &[&setup.fee_payer, &setup.from]).unwrap();

        let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp = clock.unix_timestamp.saturating_add(i64::from(DELAY_SECONDS));
        setup.svm.set_sysvar(&clock);
    }

    fn source_step(&self, minimum: u64) -> TestStep {
        let setup = &self.guarded.setup;

        source_step(setup, &self.source, &setup.fee_payer.pubkey(), minimum)
    }

    fn run(&mut self, minimum: u64) -> Result<(), Failure> {
        self.guarded.setup.svm.expire_blockhash();
        let plan = chain(&self.guarded.setup, self.source_step(minimum), self.guarded.terms(None));

        self.guarded.setup.send(&plan)
    }

    /// The digest of the transfer that reads the output of the source with `minimum`.
    fn digest(&self, minimum: u64) -> [u8; 32] {
        let transfer = self.guarded.setup.step("system.token.transfer", &system_program(), MINIMUM).unwrap();
        let ChainedInputV1 { input, output, .. } = AMOUNT_OF_FIRST;
        let source = hash(&self.source_step(minimum).documents.intent).to_bytes();

        let intent = with_zero(&transfer.documents.intent, &[AMOUNT_OF_FIRST]).unwrap();

        hashv(&[&intent, &[input.into(), output.into()], &source]).to_bytes()
    }
}

/// The intent alone, or the same intent after another source, does not start the delay.
#[test]
fn a_delay_covers_the_source_of_a_chain() {
    let mut delayed = Delayed::new();
    let transfer = delayed.guarded.setup.step("system.token.transfer", &system_program(), MINIMUM).unwrap();

    let intent = with_zero(&transfer.documents.intent, &[AMOUNT_OF_FIRST]).unwrap();
    delayed.schedule(hash(&intent).to_bytes());
    let failed = delayed.run(MINIMUM).unwrap_err();
    assert!(refused_by(&failed, GuardError::Delay), "{failed}");

    delayed.schedule(delayed.digest(MINIMUM));
    let failed = delayed.run(MINIMUM + 1).unwrap_err();
    assert!(refused_by(&failed, GuardError::Delay), "{failed}");

    delayed.run(MINIMUM).unwrap();
    assert_eq!(lamports(&delayed.guarded.setup.svm, &delayed.guarded.setup.to.pubkey()), GAIN);
}
