//! A proposal of `solana.org/bpf.program.release`, which upgrades a program whose upgrade
//! authority is the multisig's vault and sets its IDL, in one stored transaction.

use anchor_v2_testing::Signer;
use intents_planner::Plan;
use intents_program_testing::Documents;
use intents_squads::{EXECUTE, INITIATE, VOTE};

use super::*;
use crate::intents::intent_text;
use crate::svm::send_plan;
use crate::upgrade::{compiled, publish_program_documents, Release, METADATA_HEADER, RELEASE, RELEASE_IMPLEMENTATION};

/// The release's intent, with the vault as the authority.
pub(super) struct ReleaseIntents {
    intent: Documents,
    release: Release,
}

pub(super) fn release_setup(setup: &mut Setup) -> Result<ReleaseIntents, Failure> {
    publish_program_documents(&mut setup.svm, &setup.organization)?;
    let release = Release::place(&mut setup.svm, &setup.vault)?;
    // The loader refuses to upgrade a program in the slot that deployed it.
    let slot = setup.svm.get_sysvar::<solana_clock::Clock>().slot;
    setup.svm.warp_to_slot(slot.saturating_add(1));

    let vault = setup.vault;
    let catalog = compiled(&setup.organization)?;
    let intent = catalog
        .compile_intent(&intent_text(RELEASE, RELEASE_IMPLEMENTATION, &release.release_inputs(&vault)))
        .map_err(report)?;

    Ok(ReleaseIntents { intent: Documents::from_compiled(intent, &vault), release })
}

/// The proposal of the release at the next index by `setup.voter`.
pub(super) fn propose_release(setup: &Setup, intents: &ReleaseIntents, fee_payer: &Address) -> Result<Plan, Failure> {
    propose_release_with(setup, intents, fee_payer, &ProposalOptions::default())
}

pub(super) fn propose_release_with(
    setup: &Setup,
    intents: &ReleaseIntents,
    fee_payer: &Address,
    options: &ProposalOptions,
) -> Result<Plan, Failure> {
    let inputs = intents.release.release_inputs(&setup.vault);
    let transaction = stated_text(RELEASE, RELEASE_IMPLEMENTATION, &inputs);

    propose(setup, compiled(&setup.organization)?, &transaction, fee_payer, options)
}

/// The proposal of the release at the next index, whose registry rent `fee_payer` pays. A Vector
/// account never pays the rent, because its address cannot be a rent payer.
pub(super) fn propose_release_paid_by(
    setup: &Setup,
    intents: &ReleaseIntents,
    fee_payer: &Address,
) -> Result<Plan, Failure> {
    let options = ProposalOptions { registry_rent_payer: Some(*fee_payer), ..ProposalOptions::default() };

    propose_release_with(setup, intents, fee_payer, &options)
}

/// The release's nested block, with both hashes in its message. A label of the vault can follow it.
fn release_text(setup: &Setup, intents: &ReleaseIntents) -> String {
    format!("\n  solana.org/bpf.program.release@2.3.0\n  {}", intents.release.release_text(&setup.vault))
}

#[test]
fn a_member_proposes_approves_and_executes_a_release() {
    let (mut setup, member) = keypair_setup(INITIATE | VOTE | EXECUTE).unwrap();
    let intents = release_setup(&mut setup).unwrap();

    let plan = propose_release(&setup, &intents, &member.pubkey()).unwrap();
    let proposed = format!("propose tx 2 of {} as {}\n  ", setup.multisig, setup.voter);
    assert!(plan.message.contains(&proposed), "{}", plan.message);
    assert!(plan.message.contains(&release_text(&setup, &intents)), "{}", plan.message);
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
    assert_eq!(super::checked::stored_intent(&setup, NEXT_INDEX).unwrap(), intents.intent.intent);

    let approve = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    assert!(approve.message.contains(&release_text(&setup, &intents)), "{}", approve.message);
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(APPROVED));

    let execute = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &execute, &[&member]).unwrap();
    assert!(intents.release.landed(&setup.svm));
}

/// A release whose IDL is `growth` bytes longer than the stored IDL, with the metadata account at
/// the rent of the stored IDL. One member proposes, approves and executes it.
struct GrownRelease {
    setup: Setup,
    member: Keypair,
    intents: ReleaseIntents,
    idl: Vec<u8>,
    growth_rent: u64,
}

impl GrownRelease {
    fn new(growth: usize) -> Result<Self, Failure> {
        let (mut setup, member) = keypair_setup(INITIATE | VOTE | EXECUTE)?;
        let intents = release_setup(&mut setup)?;
        let stored = setup.svm.get_account(&intents.release.metadata).ok_or_else(|| failure("no metadata".into()))?;
        let idl = vec![b' '; stored.data.len().saturating_sub(METADATA_HEADER).saturating_add(growth)];
        intents.release.write_idl(&mut setup.svm, &setup.vault, &idl)?;
        let rent = |len: usize| setup.svm.minimum_balance_for_rent_exemption(len);
        let growth_rent = rent(METADATA_HEADER.saturating_add(idl.len())).saturating_sub(rent(stored.data.len()));

        Ok(Self { setup, member, intents, idl, growth_rent })
    }

    /// The execution's rent payer adds the rent of the growth, which `rent_cap` bounds.
    fn execute(&mut self, rent_cap: Option<u64>) -> Result<(), Failure> {
        let fee_payer = self.member.pubkey();
        let options = ProposalOptions { rent_cap, ..ProposalOptions::default() };
        let plan = propose_release_with(&self.setup, &self.intents, &fee_payer, &options)?;
        send_plan(&mut self.setup.svm, &plan, &[&self.member])?;

        for vote in [Vote::Approve, Vote::Execute] {
            let plan = vote_plan(&self.setup, vote, NEXT_INDEX, &fee_payer)?;
            send_plan(&mut self.setup.svm, &plan, &[&self.member])?;
        }

        Ok(())
    }
}

/// The proposal's rent cap bounds what the execution adds to the metadata account.
#[test]
fn a_release_of_a_larger_idl_runs_within_the_rent_cap_of_its_proposal() {
    let mut release = GrownRelease::new(1_000).unwrap();

    release.execute(Some(release.growth_rent)).unwrap();

    let metadata = release.setup.svm.get_account(&release.intents.release.metadata).unwrap();
    assert_eq!(metadata.data.get(METADATA_HEADER..), Some(release.idl.as_slice()));
    assert_eq!(metadata.lamports, release.setup.svm.minimum_balance_for_rent_exemption(metadata.data.len()));
}

/// The guards bound the rent payer by the stored rent cap, which is zero when the proposal sets none.
#[test]
fn a_release_of_a_larger_idl_without_a_rent_cap_fails_when_it_runs() {
    let mut release = GrownRelease::new(1_000).unwrap();

    let failed = release.execute(None).unwrap_err();

    assert!(failed.to_string().contains("postcondition: Violated"), "{failed}");
    assert_eq!(proposal_status(&release.setup, NEXT_INDEX), Some(APPROVED));
}

/// The owner reads both hashes in the text that they sign. Under the Vector account,
/// the registry calls the Squads builder and the release's builder.
#[test]
fn a_vector_member_proposes_a_release_that_its_owner_read() {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE).unwrap();
    let intents = release_setup(&mut member.squads).unwrap();
    let fee_payer = member.payer().pubkey();

    let plan = propose_release_paid_by(&member.squads, &intents, &fee_payer).unwrap();
    let text = member.text(&plan).unwrap();
    assert!(text.contains(&release_text(&member.squads, &intents)), "{text}");
    assert!(text.len() <= RELEASE_TEXT_BUDGET, "{}: {text}", text.len());

    member.land(&plan).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
}

/// The owner reads the release in the approval and in the execution. A vote with the verify record's
/// text fits a v1 transaction.
#[test]
fn a_vector_member_approves_and_executes_a_release_that_its_owner_read() {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE | VOTE | EXECUTE).unwrap();
    let intents = release_setup(&mut member.squads).unwrap();
    let fee_payer = member.payer().pubkey();

    let plan = propose_release_paid_by(&member.squads, &intents, &fee_payer).unwrap();
    member.land(&plan).unwrap();

    for vote in [Vote::Approve, Vote::Execute] {
        let plan = vote_plan(&member.squads, vote, NEXT_INDEX, &fee_payer).unwrap();
        let text = member.text(&plan).unwrap();
        assert!(text.contains(&release_text(&member.squads, &intents)) && Setup::fits_a_ledger(&text), "{text}");

        let instructions = member.signed(&plan).unwrap();
        let size = crate::vector::sizes(&member.payer(), &instructions).unwrap().transaction;
        assert!(size <= VECTOR_PROPOSAL_BUDGET, "{size}");

        member.send(&instructions).unwrap();
    }

    assert!(intents.release.landed(&member.squads.svm));
}

/// A Ledger signs an off-chain message of at most 1,212 bytes. The Vector owner's proposal text is
/// the longest text of a release, at 1,175 bytes with these addresses. A real address is up to two
/// characters longer than a test address, so the budget keeps a margin for each one.
const RELEASE_TEXT_BUDGET: usize = 1_185;

/// Each send refuses a transaction over the 4,096 bytes of a v1 transaction. These budgets keep a
/// margin under that limit. A proposal holds the arguments of the release twice: once in the stored
/// `execute`, and once in the proposal's own intent.
const PLAIN_PROPOSAL_BUDGET: usize = 3_400;
const VECTOR_PROPOSAL_BUDGET: usize = 4_000;
/// A plain proposal whose stored message loads every key that it can from one table.
const TABLE_PROPOSAL_BUDGET: usize = 3_600;

#[test]
fn a_release_proposal_fits_a_v1_transaction_with_a_margin() {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE).unwrap();
    let intents = release_setup(&mut member.squads).unwrap();
    let fee_payer = member.payer().pubkey();

    let plan = propose_release_paid_by(&member.squads, &intents, &fee_payer).unwrap();
    let instructions = member.signed(&plan).unwrap();
    let vector_size = crate::vector::sizes(&member.payer(), &instructions).unwrap().transaction;
    assert!(vector_size <= VECTOR_PROPOSAL_BUDGET, "{vector_size}");

    let setup = &mut member.squads;
    let plain = propose_release(setup, &intents, &fee_payer).unwrap();
    let plain_size = intents_program_testing::v1_size(&plain.transaction).unwrap();
    assert!(plain_size <= PLAIN_PROPOSAL_BUDGET, "{plain_size}");

    let stored = super::checked::Compact::of_plan(&plain).unwrap();
    let keys = stored.keys().iter().filter(|key| !key.role.signer()).map(|key| solana(&key.address));
    let table = Address::new_unique();
    super::lookup::set_table_of(setup, &table, &keys.collect::<Vec<_>>()).unwrap();
    let options = ProposalOptions { lookup_tables: vec![table], ..ProposalOptions::default() };
    let with_table = propose_release_with(setup, &intents, &fee_payer, &options).unwrap();
    let table_size = intents_program_testing::v1_size(&with_table.transaction).unwrap();
    assert!(table_size <= TABLE_PROPOSAL_BUDGET, "{table_size}");
}

/// The sizes of the release proposal, plain and under a Vector account, and the compute of
/// its plain proposal and execution. Run with `--ignored --nocapture`.
#[test]
#[ignore]
#[allow(clippy::print_stdout, reason = "a measurement prints its result")]
fn measure_release_proposal() {
    let mut vector = Member::with_permissions(Scoping::Open, INITIATE).unwrap();
    let intents = release_setup(&mut vector.squads).unwrap();
    let fee_payer = vector.payer().pubkey();
    let plan = propose_release_paid_by(&vector.squads, &intents, &fee_payer).unwrap();
    let instructions = vector.signed(&plan).unwrap();
    let sizes = crate::vector::sizes(&vector.payer(), &instructions).unwrap();
    println!("MEASURE release proposal under a Vector account: {} bytes", sizes.transaction);
    println!("MEASURE release proposal: {} bytes", intents_program_testing::v1_size(&plan.transaction).unwrap());

    let (mut setup, member) = keypair_setup(INITIATE | VOTE | EXECUTE).unwrap();
    let intents = release_setup(&mut setup).unwrap();
    let plan = propose_release(&setup, &intents, &member.pubkey()).unwrap();
    let sent = send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
    println!("MEASURE release proposal: {} CU", sent.compute_units_consumed);
    let approve = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    let execute = vote_plan(&setup, Vote::Execute, NEXT_INDEX, &member.pubkey()).unwrap();
    let sent = send_plan(&mut setup.svm, &execute, &[&member]).unwrap();
    let size = intents_program_testing::v1_size(&execute.transaction).unwrap();
    println!("MEASURE release execute: {} CU, {size} bytes", sent.compute_units_consumed);
}
