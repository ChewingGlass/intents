//! Attacks on a batch, one test each. A vote covers every transaction of the batch, in order, and
//! each stored message is the `execute` that its member signed.
//!
//! | Attack | Refused by |
//! | :-- | :-- |
//! | An addition's builder stores another message | the registry in the addition |
//! | A vote's text omits a transaction | the text says that nothing checks it, and a Vector vote fails |
//! | A vote names the transactions in another order | the planner, and the registry in the vote |
//! | The batch grows after the text was signed | the registry in the vote |
//! | One transaction stores another form | the text says that nothing checks it, and a Vector vote fails |
//! | A transaction runs before its turn, or again | the builder, and Squads |
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "the helpers panic like their tests")]

use anchor_v2_testing::{Keypair, Signer};
use intents_registry_client::instruction_discriminator;
use registry::RegistryError;

use super::attacks::{assert_only_the_stated_message_is_stored, messages_of_another_form, transfer_text, Storer};
use super::batch::{land, Action, BatchRead, BATCH};
use super::checked::{failed_in, Compact};
use super::propose::vote_of_the_vault;
use super::raw_batch::{add_args, RawBatch};
use super::*;
use crate::svm::send_plan;

const ADD_TO_BATCH: Storer = Storer {
    interface: "multisig.addToBatch",
    range: "^1",
    verb: "add tx {inputs.transactionNumber} to batch {inputs.transactionIndex}",
    discriminator: [0x59, 0x64, 0xe0, 0x12, 0x45, 0x46, 0x36, 0x4c],
    message_offset: 9,
    inputs: r#", "transactionNumber": 1"#,
};

/// The builder's framework error for a build that derives more addresses than the signed args hold
/// bumps for. A batch that grew has one more transaction address.
const WRONG_BUMPS: &str = "custom program error: 0x5d1b0007";

/// The message of the transfer of `amount` that a registry proposal stores.
fn transfer_message(setup: &Setup, amount: u64, expires_at: Option<u64>) -> Result<Compact, Failure> {
    let fee_payer = setup.proposer.pubkey();
    let options = ProposalOptions { registry_rent_payer: Some(fee_payer), expires_at, ..ProposalOptions::default() };
    let mut catalog = catalog(&setup.organization);
    catalog.compile_interface(definitions::TOKEN_TRANSFER).map_err(report)?;
    catalog.compile_implementation(definitions::SYSTEM_TRANSFER).map_err(report)?;

    Compact::of_plan(&propose(setup, catalog, &transfer_text(setup, amount), &fee_payer, &options)?)
}

/// An active batch of `messages` that the proposer stores.
fn open_batch(setup: &mut Setup, messages: &[Compact]) -> Result<(), Failure> {
    let batch = RawBatch::create(setup)?;

    for (number, message) in (1..).zip(messages) {
        batch.add(setup, number, message)?;
    }

    batch.activate(setup)
}

fn two_transfers(setup: &Setup) -> Result<[Compact; 2], Failure> {
    Ok([transfer_message(setup, SOL, None)?, transfer_message(setup, 2 * SOL, None)?])
}

#[test]
fn an_addition_whose_builder_stores_another_message_is_refused() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let honest = transfer_message(&setup, SOL, None).unwrap();
    let call = |setup: &Setup, message: &Compact| {
        let message = message.encode(&[spec_address(&setup.vault)]).unwrap();

        [&instruction_discriminator("batch_add_transaction")[..], &add_args(&message).unwrap()].concat()
    };

    assert_only_the_stated_message_is_stored(&mut setup, &member, &ADD_TO_BATCH, &honest, call);
}

/// A vote that leaves one `execute` out shows that transaction as unchecked. A keypair can sign that
/// text. A Vector vote fails.
#[test]
fn a_vote_that_omits_a_transaction_says_so_and_a_vector_vote_fails() {
    let mut member = Member::new(Scoping::Open).unwrap();
    let messages = two_transfers(&member.squads).unwrap();
    open_batch(&mut member.squads, &messages).unwrap();
    let whole = Action::approve(&member.squads).unwrap();

    for omitted in [0, 1] {
        let mut partial = Action::approve(&member.squads).unwrap();
        partial.executes.remove(omitted);
        let plan = member.plan_batch(&partial).unwrap();
        assert!(plan.message.contains(UNKNOWN) && plan.message.contains(NOT_CHECKED), "{}", plan.message);

        let refused = member.land(&plan).unwrap_err();
        assert!(refused.is(RegistryError::UncheckedOutput), "{refused}");
        assert_eq!(proposal_status(&member.squads, BATCH), Some(ACTIVE));
    }

    member.land_batch(&whole).unwrap();
    assert_eq!(proposal_status(&member.squads, BATCH), Some(APPROVED));
}

/// The text shows the transactions in the order in which Squads runs them.
#[test]
fn a_vote_cannot_reorder_the_transactions() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let messages = two_transfers(&setup).unwrap();
    open_batch(&mut setup, &messages).unwrap();
    let approve = Action::approve(&setup).unwrap();
    let plan = approve.plan(&setup, &member.pubkey()).unwrap();
    let shown = |amount: &str| plan.message.find(&format!("transfer {amount} SOL")).unwrap();
    assert!(shown("1") < shown("2"), "{}", plan.message);

    let mut reordered = Action::approve(&setup).unwrap();
    reordered.executes.reverse();
    let refused = reordered.plan(&setup, &member.pubkey()).unwrap_err();
    assert!(refused.error.contains("NestedCallDiffers"), "{refused}");

    let [first, second] = &approve.executes[..] else { unreachable!("two transfers") };
    assert_eq!(first.len(), second.len());
    let mut lying = plan;
    let data = &mut lying.transaction.instructions[lying.intents[0].verify.unwrap()].data;
    let placeholder = vec![0xff; first.len()];
    let swaps = [(first, &placeholder), (second, first), (&placeholder, second)];
    assert_eq!(swaps.map(|(from, to)| replace_all(data, from, to)), [1; 3]);

    let failed = send_plan(&mut setup.svm, &lying, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::NestedCallDiffers) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!(proposal_status(&setup, BATCH), Some(ACTIVE));
}

/// Squads adds nothing to an active batch. The test puts the draft back, adds a transaction and opens
/// the batch again, so a vote signed over one transaction meets a batch of two.
#[test]
fn a_vote_signed_before_the_batch_grew_is_refused() {
    let mut member = Member::new(Scoping::Open).unwrap();
    let [first, second] = two_transfers(&member.squads).unwrap();
    let batch = RawBatch::create(&mut member.squads).unwrap();
    batch.add(&mut member.squads, 1, &first).unwrap();
    let draft = batch.snapshot(&member.squads).unwrap();
    batch.activate(&mut member.squads).unwrap();
    assert!(batch.add(&mut member.squads, 2, &second).is_err());

    let approve = Action::approve(&member.squads).unwrap();
    let plan = member.plan_batch(&approve).unwrap();
    let signed = member.signed(&plan).unwrap();

    batch.restore(&mut member.squads, draft).unwrap();
    batch.add(&mut member.squads, 2, &second).unwrap();
    batch.activate(&mut member.squads).unwrap();

    let refused = member.send(&signed).unwrap_err();
    assert!(refused.to_string().contains(WRONG_BUMPS), "{refused}");
    assert_eq!(proposal_status(&member.squads, BATCH), Some(ACTIVE));
}

/// The same for a keypair, whose signature covers the instructions and not the text.
#[test]
fn a_keypair_vote_signed_before_the_batch_grew_is_refused() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let [first, second] = two_transfers(&setup).unwrap();
    let batch = RawBatch::create(&mut setup).unwrap();
    batch.add(&mut setup, 1, &first).unwrap();
    let draft = batch.snapshot(&setup).unwrap();
    batch.activate(&mut setup).unwrap();
    let plan = Action::approve(&setup).unwrap().plan(&setup, &member.pubkey()).unwrap();

    batch.restore(&mut setup, draft).unwrap();
    batch.add(&mut setup, 2, &second).unwrap();
    batch.activate(&mut setup).unwrap();

    let refused = send_plan(&mut setup.svm, &plan, &[&member]).unwrap_err();
    assert!(refused.to_string().contains(WRONG_BUMPS), "{refused}");
    assert_eq!(proposal_status(&setup, BATCH), Some(ACTIVE));
}

/// One transaction of the batch is no `execute`. A vote shows the others, and says that nothing checks
/// that one. A keypair can vote for it, and a Vector member cannot.
#[test]
fn an_unchecked_transaction_in_a_batch_is_shown_and_a_vector_vote_fails() {
    let mut member = Member::new(Scoping::Open).unwrap();
    let honest = transfer_message(&member.squads, SOL, None).unwrap();
    let (_, unchecked) = messages_of_another_form(&member.squads, &honest).remove(0);
    open_batch(&mut member.squads, &[honest.clone(), unchecked.clone(), honest]).unwrap();
    let approve = Action::approve(&member.squads).unwrap();
    assert_eq!(approve.executes.len(), 2);
    assert!(BatchRead::of(&member.squads).unwrap().executes[1].is_empty());

    let plan = member.plan_batch(&approve).unwrap();
    assert_eq!(plan.message.matches(NOT_CHECKED).count(), 1, "{}", plan.message);
    assert_eq!(plan.message.matches(CHECKED).count(), 2, "{}", plan.message);
    let refused = member.land(&plan).unwrap_err();
    assert!(refused.is(RegistryError::UncheckedOutput), "{refused}");
    assert_eq!(proposal_status(&member.squads, BATCH), Some(ACTIVE));

    let (mut setup, keypair) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let honest = transfer_message(&setup, SOL, None).unwrap();
    let (_, unchecked) = messages_of_another_form(&setup, &honest).remove(0);
    open_batch(&mut setup, &[honest, unchecked]).unwrap();
    let approve = Action::approve(&setup).unwrap();
    let plan = land(&mut setup, &keypair, &approve).unwrap();
    assert!(plan.message.contains(NOT_CHECKED), "{}", plan.message);
    assert_eq!(proposal_status(&setup, BATCH), Some(APPROVED));
}

/// The second transaction expires. No vote covers the batch after that, and the `execute` that the
/// registry runs refuses it when a member executes a plan from before the expiry.
#[test]
fn an_expired_transaction_stops_a_vote_and_its_execution() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let now = u64::try_from(setup.svm.get_sysvar::<solana_clock::Clock>().unix_timestamp).unwrap();
    let expires_at = now + 3_600;
    let messages =
        [transfer_message(&setup, SOL, None).unwrap(), transfer_message(&setup, 2 * SOL, Some(expires_at)).unwrap()];
    open_batch(&mut setup, &messages).unwrap();
    let approve = Action::approve(&setup).unwrap();
    let vote = approve.plan(&setup, &member.pubkey()).unwrap();
    assert!(vote.message.contains(&format!(", expiry {expires_at}")), "{}", vote.message);
    let open = [setup.svm.get_account(&proposal(&setup)).unwrap()];
    send_plan(&mut setup.svm, &vote, &[&member]).unwrap();
    let first = Action::execute_next(&setup).unwrap();
    land(&mut setup, &member, &first).unwrap();
    let second = Action::execute_next(&setup).unwrap();
    let planned = second.plan(&setup, &member.pubkey()).unwrap();

    expire(&mut setup, expires_at);

    let refused = second.plan(&setup, &member.pubkey()).unwrap_err();
    assert!(refused.to_string().contains("expired"), "{refused}");
    let failed = send_plan(&mut setup.svm, &planned, &[&member]).unwrap_err();
    assert!(failed.is(RegistryError::IntentExpired) && failed_in(&failed, &registry::ID), "{failed}");
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);

    let [open] = open;
    let address = proposal(&setup);
    setup.svm.set_account(address, open).unwrap();
    let refused = approve.plan(&setup, &member.pubkey()).unwrap_err();
    assert!(refused.to_string().contains("expired"), "{refused}");
}

fn proposal(setup: &Setup) -> Address {
    solana(&squads::proposal_address(&spec_address(&setup.multisig), BATCH).unwrap())
}

fn expire(setup: &mut Setup, expires_at: u64) {
    let mut clock = setup.svm.get_sysvar::<solana_clock::Clock>();
    clock.unix_timestamp = i64::try_from(expires_at + 1).unwrap();
    setup.svm.set_sysvar(&clock);
}

/// A member states the number of the transaction that it executes, which must be the next one.
#[test]
fn a_batch_executes_only_in_order_and_each_transaction_once() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let messages = two_transfers(&setup).unwrap();
    open_batch(&mut setup, &messages).unwrap();
    let approve = Action::approve(&setup).unwrap();
    land(&mut setup, &member, &approve).unwrap();
    let [first, second] =
        [0, 1].map(|at| Action::execute(at + 1, approve.executes[usize::try_from(at).unwrap()].clone()));

    let early = second.plan(&setup, &member.pubkey()).unwrap_err();
    assert!(early.to_string().contains("notNextNumber"), "{early}");

    let planned = first.plan(&setup, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &planned, &[&member]).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
    let again = send_plan(&mut setup.svm, &planned, &[&member]).unwrap_err();
    assert!(failed_in(&again, &solana(&squads::SQUADS_PROGRAM)), "{again}");
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);

    land(&mut setup, &member, &second).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), 3 * SOL);
    let done = Action::execute(3, approve.executes[0].clone()).plan(&setup, &member.pubkey()).unwrap_err();
    assert!(done.to_string().contains("notApproved"), "{done}");
}

/// Each addition states its number, comes from the batch's creator, and needs the draft.
#[test]
fn an_addition_is_the_next_one_by_the_creator_of_a_draft() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let transfer = transfer_text(&setup, SOL);
    let options = ProposalOptions::default();
    let add = |number: u32| Action::add(number, &transfer, &options);
    let refusal = |setup: &Setup, member: &Keypair, number: u32| {
        add(number).plan(setup, &member.pubkey()).unwrap_err().to_string()
    };
    land(&mut setup, &member, &Action::plain("createBatch")).unwrap();

    assert!(refusal(&setup, &member, 2).contains("notNextNumber"));
    land(&mut setup, &member, &add(1)).unwrap();
    assert!(refusal(&setup, &member, 1).contains("notNextNumber"));

    land(&mut setup, &member, &Action::plain("activateBatch")).unwrap();
    assert!(refusal(&setup, &member, 2).contains("notADraft"));

    let (mut other, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    RawBatch::create(&mut other).unwrap();
    let refused = Action::add(1, &transfer_text(&other, SOL), &options).plan(&other, &member.pubkey()).unwrap_err();
    assert!(refused.to_string().contains("notTheCreator"), "{refused}");
}

#[test]
fn a_vote_on_an_empty_batch_is_refused() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    open_batch(&mut setup, &[]).unwrap();

    let refused = Action::approve(&setup).unwrap().plan(&setup, &member.pubkey()).unwrap_err();
    assert!(refused.to_string().contains("nothingLeft"), "{refused}");
}

/// The runtime refuses a call of Squads by a stored `execute`, because Squads runs that `execute`.
#[test]
fn an_addition_of_a_vote_in_another_multisig_is_refused() {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS).unwrap();
    let vote = vote_of_the_vault(&mut setup).unwrap();
    land(&mut setup, &member, &Action::plain("createBatch")).unwrap();

    let refused = Action::add(1, &vote, &ProposalOptions::default()).plan(&setup, &member.pubkey()).unwrap_err();
    assert!(refused.to_string().contains("StoredExecuteReenters"), "{refused}");
}
