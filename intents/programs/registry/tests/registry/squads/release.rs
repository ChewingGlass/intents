//! A proposal of a stated flow: `chewing.glass/bpf.program.release` upgrades a program whose upgrade
//! authority is the multisig's vault, and sets its IDL, in one stored transaction. The proposal's
//! message names the flow and each step's hash. A vote and the execution take the flow as their
//! witness, with each step as a part of the stored transaction.
//!

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_planner::{Plan, Witness};
use sdp_intents_program_testing::Documents;
use sdp_intents_squads::{EXECUTE, INITIATE, VOTE};

use super::*;
use crate::intents::intent_text;
use crate::svm::send_plan;
use crate::upgrade::{
    compiled, publish_program_documents, Release, RELEASE, RELEASE_IMPLEMENTATION, UPGRADE, UPGRADE_IMPLEMENTATION,
};

/// The release flow's intent, and its steps' intents, with the vault as the authority.
pub(super) struct ReleaseIntents {
    flow: Documents,
    steps: Vec<Vec<u8>>,
    release: Release,
}

pub(super) fn release_setup(setup: &mut Setup) -> Result<ReleaseIntents, Failure> {
    publish_program_documents(&mut setup.svm, &setup.organization)?;
    let release = Release::place(&mut setup.svm, &setup.vault)?;
    // The loader refuses to upgrade a program in the slot that deployed it.
    setup.svm.warp_to_slot(100);
    let vault = setup.vault;
    let catalog = compiled(&setup.organization)?;
    let flow = catalog
        .compile_intent(&intent_text(RELEASE, RELEASE_IMPLEMENTATION, &release.release_inputs(&vault)))
        .map_err(report)?;
    let upgrade =
        format!(r#"{{ "authority": "{vault}", "program": "{}", "buffer": "{}" }}"#, release.program, release.buffer);
    let set_idl = format!(
        r#"{{ "authority": "{vault}", "program": "{}", "buffer": "{}" }}"#,
        release.program, release.idl_buffer
    );
    let steps = [(UPGRADE, UPGRADE_IMPLEMENTATION, upgrade), ("program.setIdl", "pmp.program.setIdl", set_idl)]
        .iter()
        .map(|(interface, implementation, inputs)| {
            catalog
                .compile_intent(&intent_text(interface, implementation, inputs))
                .map(|compiled| compiled.bytes)
                .map_err(report)
        })
        .collect::<Result<_, _>>()?;

    Ok(ReleaseIntents { flow: Documents::from_compiled(flow, &vault), steps, release })
}

/// The proposal of the release at the next index by `setup.voter`.
pub(super) fn propose_release(setup: &Setup, intents: &ReleaseIntents, fee_payer: &Address) -> Result<Plan, Failure> {
    propose_release_with(setup, intents, fee_payer, &ProposalOptions::default())
}

fn propose_release_with(
    setup: &Setup,
    intents: &ReleaseIntents,
    fee_payer: &Address,
    options: &ProposalOptions,
) -> Result<Plan, Failure> {
    let inputs = intents.release.release_inputs(&setup.vault);
    let transaction = stated_text(RELEASE, RELEASE_IMPLEMENTATION, &inputs);

    propose(setup, compiled(&setup.organization)?, &transaction, fee_payer, &intents.steps, options)
}

pub(super) fn vote_on_release(
    setup: &Setup,
    intents: &ReleaseIntents,
    vote: Vote,
    fee_payer: &Address,
) -> Result<Plan, Failure> {
    let documents = vote_documents(setup, vote, NEXT_INDEX, fee_payer)?;
    let witness = Witness {
        interface: &intents.flow.interface,
        implementation: &intents.flow.implementation,
        intent: &intents.flow.intent,
        rent_payer: spec_address(&setup.vault),
        steps: &intents.steps,
    };

    prepare_for_voter(setup, &documents, &[witness], &[])
}

/// The flow's nested block with the checks that its steps share, then each step's under it with its
/// hash.
fn release_text(setup: &Setup, intents: &ReleaseIntents) -> String {
    let release = &intents.release;
    let vault = setup.vault_label();

    format!(
        "\n  chewing.glass/bpf.program.release@2.0.0\n  release\n  {CHECKED}\n    chewing.glass/bpf.program.upgrade@2.0.0\n    \
         {}\n    chewing.glass/pmp.program.setIdl@1.0.5\n    {}\n",
        release.upgrade_text(),
        release.idl_text(&vault)
    )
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
    assert_eq!(super::checked::stored_intent(&setup, NEXT_INDEX).unwrap(), intents.flow.intent);

    let approve = vote_on_release(&setup, &intents, Vote::Approve, &member.pubkey()).unwrap();
    assert!(approve.message.contains(&release_text(&setup, &intents)), "{}", approve.message);
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(APPROVED));

    let execute = vote_on_release(&setup, &intents, Vote::Execute, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &execute, &[&member]).unwrap();
    assert!(intents.release.landed(&setup.svm));
}

/// The bunker's owner reads the flow and both hashes in the text that they sign. Under the bunker,
/// the registry calls the Squads builder and the release's two builders.
#[test]
fn a_bunker_proposes_a_release_that_its_owner_read() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, INITIATE).unwrap();
    let intents = release_setup(&mut setup).unwrap();

    let plan = propose_release(&setup, &intents, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    assert!(call.text.contains(&release_text(&setup, &intents)), "{}", call.text);
    assert!(call.text.len() <= RELEASE_TEXT_BUDGET, "{}: {}", call.text.len(), call.text);
    assert!(plan.message.len() < call.text.len());

    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
}

/// The bunker's owner reads the release in the approval and in the execution too. The witness holds
/// each step as its versions, so a vote with the verify record's text fits a v1 transaction.
#[test]
fn a_bunker_approves_and_executes_a_release_that_its_owner_read() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, INITIATE | VOTE | EXECUTE).unwrap();
    let intents = release_setup(&mut setup).unwrap();

    let plan = propose_release(&setup, &intents, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();

    for vote in [Vote::Approve, Vote::Execute] {
        let plan = vote_on_release(&setup, &intents, vote, &relayer.pubkey()).unwrap();
        let call = bunker_call(&mut setup, &plan, &owner).unwrap();
        assert!(call.text.contains(&release_text(&setup, &intents)), "{}", call.text);

        let relayer_address = spec_address(&relayer.pubkey());
        let signed =
            bunker_call::signed_transaction(&call, &bunker_call::OwnerSignature::of_text([0; 64]), &relayer_address)
                .unwrap();
        let size = sdp_intents_program_testing::v1_size(&signed).unwrap();
        assert!(size <= BUNKER_PROPOSAL_BUDGET, "{size}");

        send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    }

    assert!(intents.release.landed(&setup.svm));
}

/// A Ledger signs an off-chain message of at most 1,212 bytes. The bunker owner's proposal text is
/// the longest text of a release, at 1,158 bytes with these addresses. A real address is up to two
/// characters longer than a test address, so the budget keeps a margin for each one.
const RELEASE_TEXT_BUDGET: usize = 1_170;

/// Each send refuses a transaction over the 4,096 bytes of a v1 transaction. These budgets keep a
/// margin under that limit. The stored transaction holds a check before each step, with the flow's
/// intent and each step's outputs. The plain proposal also holds the propose intent's
/// `verify_intent` and its `assert_intent`. The bunker's compact invocation references its accounts. A
/// table holds each key of the stored message in one byte.
/// The plain proposal also holds the payer's lamport guard, so its margin is smaller. The stored
/// message holds the System program and an `assert_intent` after each step. The `assert_intent`
/// after the IDL step also reads the accounts that the upgrade step writes, because Squads runs
/// that step with them writable too.
const PLAIN_PROPOSAL_BUDGET: usize = 4_055;
const BUNKER_PROPOSAL_BUDGET: usize = 4_000;
/// A plain proposal whose stored message loads every key that it can from one table.
const TABLE_PROPOSAL_BUDGET: usize = 3_600;

#[test]
fn a_release_proposal_fits_a_v1_transaction_with_a_margin() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, INITIATE).unwrap();
    let intents = release_setup(&mut setup).unwrap();
    let relayer_address = spec_address(&relayer.pubkey());

    let plan = propose_release(&setup, &intents, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    let signed =
        bunker_call::signed_transaction(&call, &bunker_call::OwnerSignature::of_text([0; 64]), &relayer_address)
            .unwrap();
    let bunker_size = sdp_intents_program_testing::v1_size(&signed).unwrap();
    assert!(bunker_size <= BUNKER_PROPOSAL_BUDGET, "{bunker_size}");

    let plain = propose_release(&setup, &intents, &relayer.pubkey()).unwrap();
    let plain_size = sdp_intents_program_testing::v1_size(&plain.transaction).unwrap();
    assert!(plain_size <= PLAIN_PROPOSAL_BUDGET, "{plain_size}");

    let stored = super::checked::Compact::of_plan(&plain).unwrap();
    let keys = stored.keys().iter().filter(|key| !key.role.signer()).map(|key| solana(&key.address));
    let table = Address::new_unique();
    super::lookup::set_table_of(&mut setup, &table, &keys.collect::<Vec<_>>()).unwrap();
    let options = ProposalOptions { lookup_tables: vec![table], ..ProposalOptions::default() };
    let with_table = propose_release_with(&setup, &intents, &relayer.pubkey(), &options).unwrap();
    let table_size = sdp_intents_program_testing::v1_size(&with_table.transaction).unwrap();
    assert!(table_size <= TABLE_PROPOSAL_BUDGET, "{table_size}");
}

/// The sizes of the two-step release proposal, plain, under a bunker, and with a table, and the
/// compute of its plain proposal and execution. Run with `--ignored --nocapture`.
#[test]
#[ignore]
fn measure_release_proposal() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, INITIATE).unwrap();
    let intents = release_setup(&mut setup).unwrap();
    let relayer_address = spec_address(&relayer.pubkey());

    let plan = propose_release(&setup, &intents, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    let signed =
        bunker_call::signed_transaction(&call, &bunker_call::OwnerSignature::of_text([0; 64]), &relayer_address)
            .unwrap();
    println!(
        "MEASURE release proposal under a bunker: {} bytes",
        sdp_intents_program_testing::v1_size(&signed).unwrap()
    );
    let plain = propose_release(&setup, &intents, &relayer.pubkey()).unwrap();
    println!("MEASURE release proposal: {} bytes", sdp_intents_program_testing::v1_size(&plain.transaction).unwrap());

    let (mut setup, member) = keypair_setup(INITIATE | VOTE | EXECUTE).unwrap();
    let intents = release_setup(&mut setup).unwrap();
    let plan = propose_release(&setup, &intents, &member.pubkey()).unwrap();
    let sent = send_plan(&mut setup.svm, &plan, &[&member]).unwrap();
    println!("MEASURE release proposal: {} CU", sent.compute_units_consumed);
    let approve = vote_on_release(&setup, &intents, Vote::Approve, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &approve, &[&member]).unwrap();
    let execute = vote_on_release(&setup, &intents, Vote::Execute, &member.pubkey()).unwrap();
    let sent = send_plan(&mut setup.svm, &execute, &[&member]).unwrap();
    let size = sdp_intents_program_testing::v1_size(&execute.transaction).unwrap();
    println!("MEASURE release execute: {} CU, {size} bytes", sent.compute_units_consumed);
}
