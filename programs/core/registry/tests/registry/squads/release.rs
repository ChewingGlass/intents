//! A proposal of `chewing.glass/bpf.program.release`, which upgrades a program whose upgrade
//! authority is the multisig's vault and sets its IDL, in one stored transaction. A vote and the
//! execution take the release as their output intent.

use anchor_v2_testing::Signer;
use intents_planner::{OutputIntent, Plan};
use intents_program_testing::Documents;
use intents_squads::{EXECUTE, INITIATE, VOTE};

use super::*;
use crate::intents::intent_text;
use crate::svm::send_plan;
use crate::upgrade::{compiled, publish_program_documents, Release, RELEASE, RELEASE_IMPLEMENTATION};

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

pub(super) fn vote_on_release(
    setup: &Setup,
    intents: &ReleaseIntents,
    vote: Vote,
    fee_payer: &Address,
) -> Result<Plan, Failure> {
    let documents = vote_documents(setup, vote, NEXT_INDEX, fee_payer)?;
    let output_intent = OutputIntent {
        interface: &intents.intent.interface,
        implementation: &intents.intent.implementation,
        intent: &intents.intent.intent,
        rent_payer: spec_address(&setup.vault),
    };

    prepare_for_voter(setup, &documents, &[output_intent])
}

/// The release's nested block, with both hashes in its message.
fn release_text(_setup: &Setup, intents: &ReleaseIntents) -> String {
    format!("\n  chewing.glass/bpf.program.release@2.1.0\n  {}\n", intents.release.release_text())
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

    let approve = vote_on_release(&setup, &intents, Vote::Approve, &member.pubkey()).unwrap();
    assert!(approve.message.contains(&release_text(&setup, &intents)), "{}", approve.message);
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(APPROVED));

    let execute = vote_on_release(&setup, &intents, Vote::Execute, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &execute, &[&member]).unwrap();
    assert!(intents.release.landed(&setup.svm));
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

/// The owner reads the release in the approval and in the execution too. A vote with the verify
/// record's text fits a v1 transaction.
#[test]
fn a_vector_member_approves_and_executes_a_release_that_its_owner_read() {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE | VOTE | EXECUTE).unwrap();
    let intents = release_setup(&mut member.squads).unwrap();
    let fee_payer = member.payer().pubkey();

    let plan = propose_release_paid_by(&member.squads, &intents, &fee_payer).unwrap();
    member.land(&plan).unwrap();

    for vote in [Vote::Approve, Vote::Execute] {
        let plan = vote_on_release(&member.squads, &intents, vote, &fee_payer).unwrap();
        let text = member.text(&plan).unwrap();
        assert!(text.contains(&release_text(&member.squads, &intents)), "{text}");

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
/// margin under that limit. The stored transaction holds the release's check, its intent and its
/// outputs. The plain proposal also holds the propose intent's `begin_intent`, its `end_intent` and
/// the payer's lamport guard. The Vector account's compact invocation references its accounts.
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
    let approve = vote_on_release(&setup, &intents, Vote::Approve, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    let execute = vote_on_release(&setup, &intents, Vote::Execute, &member.pubkey()).unwrap();
    let sent = send_plan(&mut setup.svm, &execute, &[&member]).unwrap();
    let size = intents_program_testing::v1_size(&execute.transaction).unwrap();
    println!("MEASURE release execute: {} CU, {size} bytes", sent.compute_units_consumed);
}
