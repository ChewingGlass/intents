//! A Squads member that is a Vector account. The wallet's system address is the member. The owner
//! signs the text of each vote, and the Vector program runs it through a passthrough.

use core::num::NonZeroU64;

use anchor_lang::solana_program::instruction::Instruction;
use anchor_v2_testing::litesvm::types::TransactionMetadata;
use intents_spec::builder::pin::BuilderPinV1;
use intents_spec::registry::scope::Scope;
use intents_vector_text::identity::VectorScope;
use intents_vector_text::VectorTextError;
use registry::state::index::VersionIndexV1;
use registry::state::tail::tail_offset;
use registry::{NarrowScopeArgs, RegistryError, ScopeEntryArgs, ScopeUpdate};

use crate::intents::{Published, VerifyAccounts};
use crate::svm::{send, SOL};
use crate::vector::guard::{cap, guarded_owner, Guarded};
use crate::vector::scope::{capped, entry, install, Scopes};
use crate::vector::{
    self as fixture, mldsa44, open_owner, system_address, use_signature, verify_error, TextTransaction,
};

use super::*;

pub(super) enum Wallet {
    Plain(Box<fixture::Setup>),
}

impl Wallet {
    pub(super) fn setup(&mut self) -> &mut fixture::Setup {
        match self {
            Self::Plain(setup) => setup.as_mut(),
        }
    }
}

pub(super) enum Scoping {
    Open,
    Scope(Vec<ScopeEntryArgs>),
    MlDsa44,
    /// A scope that admits `chewing.glass` and names the scope guard with a cap of 1 SOL.
    Guarded,
}

pub(super) const ML_SEED: u8 = 7;

/// The Squads fixture and the Vector fixture of its voter. The Squads fixture holds the SVM. The
/// Vector fixture reads its nonces from it only while `with_wallet` runs.
pub(super) struct Member {
    pub(super) squads: Setup,
    pub(super) wallet: Wallet,
    ml_seed: Option<u8>,
}

impl Member {
    pub(super) fn new(scoping: Scoping) -> Result<Self, Failure> {
        Self::with_permissions(scoping, ALL_PERMISSIONS)
    }

    pub(super) fn with_permissions(scoping: Scoping, permissions: u8) -> Result<Self, Failure> {
        let (owner, scope) = match scoping {
            Scoping::Open | Scoping::MlDsa44 => (open_owner(), VectorScope::Own),
            Scoping::Scope(_) | Scoping::Guarded => (guarded_owner(), VectorScope::Own),
        };
        let voter = match scoping {
            Scoping::MlDsa44 => mldsa44::voter(ML_SEED),
            Scoping::Open | Scoping::Scope(_) | Scoping::Guarded => system_address(&owner, scope),
        };
        let ml_seed = matches!(scoping, Scoping::MlDsa44).then_some(ML_SEED);
        let mut squads = setup(&voter, permissions)?;
        let published = transfer_published(&squads.organization)?;
        let svm = core::mem::replace(&mut squads.svm, LiteSVM::new());
        let mut vector = fixture::Setup::around(svm, published)?;
        let wallet = match scoping {
            Scoping::Open => {
                vector.svm.airdrop(&voter, 3 * SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;
                Wallet::Plain(Box::new(vector))
            }
            Scoping::MlDsa44 => {
                mldsa44::install(&mut vector, ML_SEED)?;
                vector.svm.airdrop(&voter, 3 * SOL).map_err(|failed| failure(format!("{:?}", failed.err)))?;
                Wallet::Plain(Box::new(vector))
            }
            Scoping::Guarded => {
                let mut guarded = Guarded::around(vector)?;
                guarded.set_rules(&[cap(Address::default(), SOL)], &[])?;
                Wallet::Plain(Box::new(guarded.setup))
            }
            Scoping::Scope(entries) => {
                let scope = Scopes::new();
                scope.create(&mut vector, entries, 300)?;
                install(&mut vector, guarded_owner(), scope.key)?;
                Wallet::Plain(Box::new(vector))
            }
        };
        squads.vector_terms = Some(PlanTerms { relay_fee: None, issued_at: fixture::NOW });
        let mut member = Self { squads, wallet, ml_seed };
        member.swap_svm();

        if member.wallet.setup().wallet.system_address() != voter {
            return Err(failure("the wallet is not the voter".to_owned()));
        }

        Ok(member)
    }

    fn swap_svm(&mut self) {
        core::mem::swap(&mut self.squads.svm, &mut self.wallet.setup().svm);
    }

    pub(super) fn with_wallet<T>(&mut self, run: impl FnOnce(&mut Wallet) -> T) -> T {
        self.swap_svm();
        let result = run(&mut self.wallet);
        self.swap_svm();

        result
    }

    pub(super) fn payer(&mut self) -> Keypair {
        self.wallet.setup().payer.insecure_clone()
    }

    pub(super) fn signed(&mut self, plan: &Plan) -> Result<Vec<Instruction>, Failure> {
        let ml_seed = self.ml_seed;

        self.with_wallet(|wallet| {
            let setup = wallet.setup();
            let statement = setup.prepare(plan, None)?;
            let text = statement.text.clone();

            owner_instructions(setup, ml_seed, statement, &text)
        })
    }

    /// The text that the owner signs for `plan`.
    pub(super) fn text(&mut self, plan: &Plan) -> Result<String, Failure> {
        self.with_wallet(|wallet| wallet.setup().prepare(plan, None).map(|statement| statement.text))
    }

    /// The instructions of `plan` with the owner's signature over `edit` of its text.
    pub(super) fn signed_text(
        &mut self,
        plan: &Plan,
        edit: impl FnOnce(&str) -> String,
    ) -> Result<Vec<Instruction>, Failure> {
        let ml_seed = self.ml_seed;

        self.with_wallet(|wallet| {
            let setup = wallet.setup();
            let statement = setup.prepare(plan, None)?;
            let text = edit(&statement.text);

            owner_instructions(setup, ml_seed, statement, &text)
        })
    }

    /// Makes the system wallet pay `fee` to the fee payer in each plan after this.
    pub(super) fn pay_relay_fee(&mut self, fee: Option<NonZeroU64>) {
        self.squads.vector_terms = self.squads.vector_terms.map(|terms| PlanTerms { relay_fee: fee, ..terms });
    }

    /// Lands `plan`, whose `execute` pays the relay fee, with the owner's signature.
    pub(super) fn land_paid(&mut self, plan: &Plan) -> Result<TransactionMetadata, Failure> {
        self.land(plan)
    }

    /// Adds `entries` to the scope, as its authority.
    pub(super) fn widen_scope(&mut self, entries: Vec<ScopeEntryArgs>) -> Result<(), Failure> {
        self.with_wallet(|wallet| {
            let scopes = Scopes::new();

            scopes.change(wallet.setup(), ScopeUpdate::Widen(entries), &scopes.admin).map(drop)
        })
    }

    /// Removes the entries of `rules` from the scope, as its authority.
    pub(super) fn narrow_scope(&mut self, rules: &[&str]) -> Result<(), Failure> {
        self.with_wallet(|wallet| {
            let setup = wallet.setup();
            let scopes = Scopes::new();
            let data = setup.svm.get_account(&scopes.key).ok_or_else(|| failure("no scope".to_owned()))?.data;
            let stored = Scope::parse(&data).map_err(|error| failure(format!("{error:?}")))?;
            let hash = |rule: &str| {
                stored
                    .entries
                    .iter()
                    .find(|entry| entry.rule().is_ok_and(|held| held == rule))
                    .map(|entry| solana_sha256_hasher::hash(bytemuck::bytes_of(entry)).to_bytes())
                    .ok_or_else(|| failure(format!("the scope holds no `{rule}`")))
            };
            let remove = rules.iter().map(|rule| hash(rule)).collect::<Result<_, _>>()?;
            let args = NarrowScopeArgs { remove, replace: Vec::new() };

            scopes.change(setup, ScopeUpdate::Narrow(args), &scopes.admin).map(drop)
        })
    }

    pub(super) fn send(&mut self, instructions: &[Instruction]) -> Result<TransactionMetadata, Failure> {
        let payer = self.payer();

        send(&mut self.squads.svm, instructions, &[&payer])
    }

    pub(super) fn land(&mut self, plan: &Plan) -> Result<TransactionMetadata, Failure> {
        let instructions = self.signed(plan)?;
        let payer = self.payer();

        send(&mut self.squads.svm, &instructions, &[&payer])
    }

    pub(super) fn propose(&mut self, index: u64) -> Result<TransactionMetadata, Failure> {
        let fee_payer = self.payer().pubkey();
        let options = ProposalOptions {
            registry_rent_payer: Some(fee_payer),
            transaction_index: Some(index),
            ..ProposalOptions::default()
        };
        let plan = propose_transfer(&self.squads, &fee_payer, Transfer::Static, &options)?;

        self.land(&plan)
    }

    pub(super) fn vote_plan(&mut self, vote: Vote, index: u64) -> Result<Plan, Failure> {
        let fee_payer = self.payer().pubkey();

        vote_plan(&self.squads, vote, index, &fee_payer)
    }

    pub(super) fn vote(&mut self, vote: Vote, index: u64) -> Result<TransactionMetadata, Failure> {
        let plan = self.vote_plan(vote, index)?;

        self.land(&plan)
    }

    pub(super) fn advance_seconds(&mut self, seconds: i64) {
        let mut clock = self.squads.svm.get_sysvar::<solana_clock::Clock>();
        clock.unix_timestamp = clock.unix_timestamp.saturating_add(seconds);
        self.squads.svm.set_sysvar(&clock);
    }

    pub(super) fn transferred(&self) -> u64 {
        lamports(&self.squads.svm, &self.squads.to)
    }
}

/// The instructions of `statement`, with the signature of `text` by the owner of the wallet.
fn owner_instructions(
    setup: &mut fixture::Setup,
    ml_seed: Option<u8>,
    statement: TextTransaction,
    text: &str,
) -> Result<Vec<Instruction>, Failure> {
    match ml_seed {
        Some(seed) => mldsa44::instructions(setup, statement, seed, text),
        None => statement.instructions(setup.owner.sign_message(text.as_bytes()).as_ref(), None),
    }
}

/// The published `system.token.transfer`, whose registry accounts the scope entries read.
fn transfer_published(organization: &Organization) -> Result<Published, Failure> {
    let mut catalog = catalog(organization);
    let interface = catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?.bytes.clone();
    let implementation = catalog.compile_implementation(definitions::SYSTEM_TRANSFER).map_err(report)?.bytes.clone();
    let version = |kind, name, document: &[u8]| {
        let target = DocumentTarget::of(document)?;

        crate::client::version_address(kind, &organization.address, name, &target.version)
            .ok_or_else(|| failure("a document has no version account".to_owned()))
    };
    let accounts = VerifyAccounts {
        interface_index: organization.index(DocumentKind::Interface, "token.transfer"),
        implementation_index: organization.index(DocumentKind::Implementation, "system.token.transfer"),
        interface_version: version(DocumentKind::Interface, "token.transfer", &interface)?,
        implementation_version: version(DocumentKind::Implementation, "system.token.transfer", &implementation)?,
    };
    let organization = Organization {
        name: organization.name.clone(),
        address: organization.address,
        authority: organization.authority.insecure_clone(),
    };

    Ok(Published {
        organization,
        accounts,
        interface: definitions::TOKEN_TRANSFER,
        implementation: definitions::SYSTEM_TRANSFER,
    })
}

const SECOND_INDEX: u64 = NEXT_INDEX + 1;

#[test]
fn an_open_vector_member_proposes_approves_and_executes_a_stored_transfer() {
    let mut member = Member::new(Scoping::Open).unwrap();

    member.propose(NEXT_INDEX).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
    assert_eq!(member.transferred(), 0);

    member.vote(Vote::Execute, NEXT_INDEX).unwrap();
    assert_eq!(member.transferred(), SOL);
}

#[test]
fn an_ml_dsa_44_member_proposes_approves_and_executes_a_stored_transfer() {
    let mut member = Member::new(Scoping::MlDsa44).unwrap();

    member.propose(NEXT_INDEX).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));

    member.vote(Vote::Execute, NEXT_INDEX).unwrap();
    assert_eq!(member.transferred(), SOL);
}

#[test]
fn an_ml_dsa_44_member_pays_the_relay_fee_that_it_signed() {
    let mut member = Member::new(Scoping::MlDsa44).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    let fee = NonZeroU64::new(5_000).unwrap();
    member.pay_relay_fee(Some(fee));
    let plan = member.vote_plan(Vote::Approve, NEXT_INDEX).unwrap();
    let voter = mldsa44::voter(ML_SEED);
    let before = lamports(&member.squads.svm, &voter);

    member.land_paid(&plan).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
    assert_eq!(before - lamports(&member.squads.svm, &voter), fee.get());
}

#[test]
fn a_scope_without_the_squads_interfaces_refuses_every_vote() {
    let transfers_only = vec![entry("interface:chewing.glass/token.transfer@^1", vec![])];
    let mut member = Member::new(Scoping::Scope(transfers_only)).unwrap();

    let refused = member.propose(NEXT_INDEX).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), None);
}

#[test]
fn a_vote_signed_for_another_proposal_or_replayed_is_refused() {
    let mut member = Member::new(Scoping::Open).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.propose(SECOND_INDEX).unwrap();
    let first = member.vote_plan(Vote::Approve, NEXT_INDEX).unwrap();
    let second = member.vote_plan(Vote::Approve, SECOND_INDEX).unwrap();
    let first = member.signed(&first).unwrap();
    let mut second = member.signed(&second).unwrap();
    use_signature(&first, &mut second).unwrap();
    let payer = member.payer();

    let refused = send(&mut member.squads.svm, &second, &[&payer]).unwrap_err();
    assert_eq!(refused.error, verify_error(VectorTextError::WrongSignature), "{refused}");
    assert_eq!(proposal_status(&member.squads, SECOND_INDEX), Some(ACTIVE));

    send(&mut member.squads.svm, &first, &[&payer]).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));

    let replayed = send(&mut member.squads.svm, &first, &[&payer]).unwrap_err();
    assert_eq!(replayed.error, verify_error(VectorTextError::WrongSignature), "{replayed}");
    assert_eq!(proposal_status(&member.squads, SECOND_INDEX), Some(ACTIVE));
}

/// The scope admits the three votes and a transfer of at most `ceiling` lamports.
fn votes_and_a_transfer_of_at_most(ceiling: u64) -> Scoping {
    let votes = ["multisig.propose@^1", "multisig.approve@^2", "multisig.execute@^3"]
        .map(|interface| entry(&format!("interface:chewing.glass/{interface}"), vec![]));

    Scoping::Scope(votes.into_iter().chain([capped(ceiling)]).collect())
}

#[test]
fn a_scope_limit_binds_the_transfer_that_a_vote_stores() {
    let mut member = Member::new(votes_and_a_transfer_of_at_most(SOL - 1)).unwrap();

    let refused = member.propose(NEXT_INDEX).unwrap_err();
    assert!(refused.is(RegistryError::OutOfScope), "{refused}");

    let mut member = Member::new(votes_and_a_transfer_of_at_most(SOL)).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();
    member.vote(Vote::Execute, NEXT_INDEX).unwrap();
    assert_eq!(member.transferred(), SOL);
}

/// A guarded member votes through `execute`, which runs the guard's hooks. Its Squads execute is a
/// direct op that writes no account that the member controls, so a guarded scope lets it run.
#[test]
fn a_guarded_vector_member_votes_and_executes() {
    let mut member = Member::new(Scoping::Guarded).unwrap();
    let counter = scope_guard::state::counter_address(&Scopes::new().key, &member.squads.voter);
    let counted = |member: &Member| member.squads.svm.get_account(&counter).map(|account| account.data);
    let registered = counted(&member);

    member.propose(NEXT_INDEX).unwrap();
    assert_ne!(counted(&member), registered, "the hooks of the proposal write the counter");
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));

    member.vote(Vote::Execute, NEXT_INDEX).unwrap();
    assert_eq!(member.transferred(), SOL);
}

/// The relay transfer writes the member in the whole transaction, so `Passthrough` names it
/// writable in the Squads execute, which builds it readonly.
#[test]
fn a_vector_member_executes_and_pays_the_relay_fee() {
    let mut member = Member::new(Scoping::Open).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();
    let fee = NonZeroU64::new(5_000).unwrap();
    member.pay_relay_fee(Some(fee));
    let voter = member.squads.voter;
    let before = lamports(&member.squads.svm, &voter);

    member.vote(Vote::Execute, NEXT_INDEX).unwrap();
    assert_eq!(member.transferred(), SOL);
    assert_eq!(before - lamports(&member.squads.svm, &voter), fee.get());
}

/// No hook counts the relay fee of a direct op, so a guarded scope refuses a fee of any size.
#[test]
fn a_guarded_vector_member_pays_no_relay_fee_for_an_execute() {
    let mut member = Member::new(Scoping::Guarded).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();
    let voter = member.squads.voter;
    let before = lamports(&member.squads.svm, &voter);

    for fee in [1, SOL] {
        member.pay_relay_fee(NonZeroU64::new(fee));
        let refused = member.vote(Vote::Execute, NEXT_INDEX).unwrap_err();

        assert!(refused.is(RegistryError::GuardedDirect), "{refused}");
        assert_eq!(lamports(&member.squads.svm, &voter), before);
    }

    member.pay_relay_fee(None);
    member.vote(Vote::Execute, NEXT_INDEX).unwrap();
    assert_eq!(member.transferred(), SOL);
}

/// The pin is the last record of the implementation index, so the shorter index holds none.
#[test]
fn check_direct_refuses_a_builder_without_a_pin() {
    let mut member = Member::new(Scoping::Open).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();
    let index = member.squads.organization.index(DocumentKind::Implementation, "squads.v4.execute");
    let mut account = member.squads.svm.get_account(&index).unwrap();
    account.data.truncate(account.data.len() - core::mem::size_of::<BuilderPinV1>());
    let lists_at = tail_offset::<VersionIndexV1>();
    let lists_len = u32::try_from(account.data.len() - lists_at).unwrap();
    account.data[lists_at - 4..lists_at].copy_from_slice(&lists_len.to_le_bytes());
    member.squads.svm.set_account(index, account).unwrap();

    let refused = member.vote(Vote::Execute, NEXT_INDEX).unwrap_err();
    assert!(refused.is(RegistryError::UnpinnedDirectBuilder), "{refused}");
    assert_eq!(member.transferred(), 0);
}

/// The plan of an approval by an implementation that runs as a direct op, whose builder is pinned.
fn direct_approval(member: &mut Member) -> Result<Plan, Failure> {
    let fee_payer = member.payer().pubkey();
    let setup = &mut member.squads;
    let implementation = definitions::SQUADS_V4_APPROVE
        .replacen("squads.v4.approve", "squads.v4.directApprove", 1)
        .replacen(r#"  "applies""#, r#"  "runs": "direct", "applies""#, 1);
    let inputs = format!(
        r#"{{ "member": "{}", "multisig": "{}", "transactionIndex": "{NEXT_INDEX}" }}"#,
        setup.voter, setup.multisig,
    );
    let intent = crate::intents::intent_text("multisig.approve", "squads.v4.directApprove@^2", &inputs);

    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(definitions::MULTISIG_APPROVE).map_err(report)?;
    let document = catalog.compile_implementation(&implementation).map_err(report)?.bytes.clone();
    let documents = Documents::from_compiled(catalog.compile_intent(&intent).map_err(report)?, &fee_payer);

    let interface = setup.organization.index(DocumentKind::Interface, "multisig.approve");
    let published =
        setup.organization.publish(&mut setup.svm, "squads.v4.directApprove", &document, Some(interface))?;
    let index = setup.organization.index(DocumentKind::Implementation, "squads.v4.directApprove");
    let approval = setup.organization.approval(&interface, &index);
    let version = DocumentTarget::of(&document)?.version;
    setup.organization.pin_builder(&mut setup.svm, &approval, &published, &version, &squads_builder::ID)?;
    setup.organization.approve(&mut setup.svm, &approval, &version)?;
    let stored = checked::stored_read(setup, NEXT_INDEX)?.map(|stored| stored.execute);

    prepare_for_voter(setup, &documents, stored.as_slice())
}

/// An approval that runs as a direct op, with its builder pinned. Its output is a nested call, which
/// only `execute` and `check_render` check.
#[test]
fn check_direct_refuses_a_recipe_that_names_a_nested_call() {
    let mut member = Member::new(Scoping::Open).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    let plan = direct_approval(&mut member).unwrap();

    let refused = member.land(&plan).unwrap_err();
    assert!(refused.is(RegistryError::NestedIntent), "{refused}");
}

/// A Vector member proposes and approves the stored transfer, then executes it.
#[test]
#[ignore]
fn measure_vector_member_execute() {
    let mut member = Member::new(Scoping::Open).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();

    let plan = member.vote_plan(Vote::Execute, NEXT_INDEX).unwrap();
    let instructions = member.signed(&plan).unwrap();
    let payer = member.payer();
    let sent = send(&mut member.squads.svm, &instructions, &[&payer]).unwrap();
    assert_eq!(member.transferred(), SOL);
    fixture::report("MEASURE vector member squads execute", &payer, &instructions, &sent).unwrap();
}
