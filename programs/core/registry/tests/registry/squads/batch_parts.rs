//! An approval of a batch in parts. Each part records in the member's review the transactions that its
//! text shows, and the part that shows the last transaction casts the vote. The tests of
//! `record_review` and `close_review` alone are in `squads-builder/tests/review.rs`.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "the helpers panic like their tests")]

use core::ops::RangeInclusive;
use core::slice::from_ref;

use anchor_v2_testing::{Keypair, Signer};
use squads_builder::review::{ReviewError, REVIEW_SEED};

use super::attacks::transfer_text;
use super::batch::{land, open_token_batch, Action, BatchRead, TokenSend, AMOUNT, BATCH, RELAY_FEE};
use super::checked::failed_in;
use super::*;
use crate::svm::send_plan;
use crate::vector::scope::entry;

const SIGNATURE_FEE: u64 = 5_000;

/// The review of `member` for the batch.
fn review_address(setup: &Setup, member: &Address) -> Address {
    let proposal = squads::proposal_address(&spec_address(&setup.multisig), BATCH).unwrap();

    Address::find_program_address(&[REVIEW_SEED, &proposal.0, member.as_ref()], &squads_builder::ID).0
}

/// The lamports of the voter's review, which is 0 when there is none.
fn review_rent(setup: &Setup) -> u64 {
    lamports(&setup.svm, &review_address(setup, &setup.voter))
}

/// The keypair member's open batch of `count` SOL transfers.
fn open_transfers(count: u32) -> Result<(Setup, Keypair), Failure> {
    let (mut setup, member) = keypair_setup(ALL_PERMISSIONS)?;
    land(&mut setup, &member, &Action::plain("createBatch"))?;

    for number in 1..=count {
        let add = Action::add(number, &transfer_text(&setup, SOL), &ProposalOptions::default());
        land(&mut setup, &member, &add)?;
    }

    land(&mut setup, &member, &Action::plain("activateBatch"))?;

    Ok((setup, member))
}

fn land_part(setup: &mut Setup, member: &Keypair, part: RangeInclusive<u32>) -> Result<Plan, Failure> {
    let approve = Action::approve_part(setup, part)?;

    land(setup, member, &approve)
}

/// The builder's `record_review` refuses `part`, in the simulation of its plan.
fn assert_out_of_order(setup: &Setup, member: &Keypair, part: RangeInclusive<u32>) {
    let approve = Action::approve_part(setup, part.clone()).unwrap();
    let refused = approve.plan(setup, &member.pubkey()).unwrap_err();

    assert!(refused.is(ReviewError::OutOfOrder) && failed_in(&refused, &squads_builder::ID), "{part:?}: {refused}");
}

/// Approves `sends` in `parts`. Each text shows the transfers of its part and of no other part, and only
/// the last part changes the proposal and closes the review.
fn approve_in_parts(member: &mut Member, sends: &[TokenSend], parts: &[RangeInclusive<u32>]) {
    let size = u32::try_from(sends.len()).unwrap();

    for part in parts {
        let read = BatchRead::of(&member.squads).unwrap();
        assert_eq!((read.next_review, read.size()), (*part.start(), size));

        let approve = Action::approve_part(&member.squads, part.clone()).unwrap();
        let text = member.land_batch(&approve).unwrap();
        let (first, last) = (part.start(), part.end());
        let (multisig, voter) = (member.squads.multisig, member.squads.voter);
        let stated = format!(
            "approve txs {first} to {last} of {size} in batch {BATCH} of {multisig} as {voter}; tx {size} casts the vote"
        );
        assert!(text.contains(&stated) && Setup::fits_a_ledger(&text), "{text}");

        for (number, send) in (1..).zip(sends) {
            assert_eq!(text.contains(&send.to.to_string()), part.contains(&number), "transaction {number}: {text}");
        }

        let status = if *last == size { APPROVED } else { ACTIVE };
        assert_eq!(proposal_status(&member.squads, BATCH), Some(status));
        assert_eq!(review_rent(&member.squads) == 0, *last == size);
    }
}

/// The member's own lamports pay for the review and get them back, so the vote costs only the relay fees.
fn approve_for_the_relay_fees(member: &mut Member, sends: &[TokenSend], parts: &[RangeInclusive<u32>]) {
    let before = lamports(&member.squads.svm, &member.squads.voter);

    approve_in_parts(member, sends, parts);

    let fees: u64 = parts.iter().map(|_| RELAY_FEE.get()).sum();
    let after = lamports(&member.squads.svm, &member.squads.voter);
    assert_eq!(before.checked_sub(after), Some(fees));
}

fn approve_and_execute_five_token_sends(scoping: Scoping) {
    let (mut member, sends) = open_token_batch(scoping, 5).unwrap();
    approve_for_the_relay_fees(&mut member, &sends, &[1..=2, 3..=4, 5..=5]);

    for send in &sends {
        let execute = Action::execute_next(&member.squads).unwrap();
        member.land_batch(&execute).unwrap();
        assert_eq!(send.received(&member.squads), Some(AMOUNT));
    }

    assert_eq!(proposal_status(&member.squads, BATCH), Some(EXECUTED));
}

#[test]
fn an_open_vector_member_approves_five_token_sends_in_parts() {
    approve_and_execute_five_token_sends(Scoping::Open);
}

#[test]
fn a_scoped_vector_member_approves_five_token_sends_in_parts() {
    approve_and_execute_five_token_sends(Scoping::Scope(vec![entry("org:chewing.glass", vec![])]));
}

#[test]
fn an_ml_dsa_44_member_approves_five_token_sends_in_parts() {
    approve_and_execute_five_token_sends(Scoping::MlDsa44);
}

/// A part of three token sends renders 1,091 bytes, more than the registry returns, so an only part
/// holds at most two.
#[test]
fn an_only_part_votes_and_leaves_no_review() {
    for count in [1, 2] {
        let (mut member, sends) = open_token_batch(Scoping::Open, count).unwrap();
        approve_for_the_relay_fees(&mut member, &sends, from_ref(&(1..=count)));
    }
}

#[test]
fn a_keypair_member_approves_five_transfers_in_parts() {
    let (mut setup, member) = open_transfers(5).unwrap();

    for part in [1..=2, 3..=4, 5..=5] {
        assert_eq!(proposal_status(&setup, BATCH), Some(ACTIVE));
        let plan = land_part(&mut setup, &member, part.clone()).unwrap();
        assert_eq!(plan.message.matches(&setup.transfer_block()).count(), part.count(), "{}", plan.message);
    }

    assert_eq!((proposal_status(&setup, BATCH), review_rent(&setup)), (Some(APPROVED), 0));

    for _ in 1..=5 {
        let execute = Action::execute_next(&setup).unwrap();
        land(&mut setup, &member, &execute).unwrap();
    }

    assert_eq!(lamports(&setup.svm, &setup.to), 5 * SOL);
}

/// Six transactions, of which the member read two. A last part that skips some casts no vote.
#[test]
fn a_part_that_skips_repeats_or_overlaps_is_refused() {
    let (mut setup, member) = open_transfers(6).unwrap();

    for skipping in [2..=3, 4..=6, 6..=6] {
        assert_out_of_order(&setup, &member, skipping);
    }

    let first = Action::approve_part(&setup, 1..=2).unwrap().plan(&setup, &member.pubkey()).unwrap();
    send_plan(&mut setup.svm, &first, &[&member]).unwrap();
    let replayed = send_plan(&mut setup.svm, &first, &[&member]).unwrap_err();
    assert!(replayed.is(ReviewError::OutOfOrder) && failed_in(&replayed, &squads_builder::ID), "{replayed}");

    for wrong in [1..=2, 1..=6, 2..=6, 4..=6, 6..=6] {
        assert_out_of_order(&setup, &member, wrong);
    }

    assert_eq!(BatchRead::of(&setup).unwrap().next_review, 3);
    assert_eq!(proposal_status(&setup, BATCH), Some(ACTIVE));
    land_part(&mut setup, &member, 3..=6).unwrap();
    assert_eq!(proposal_status(&setup, BATCH), Some(APPROVED));
}

/// The keypair member planned the last part when the count was right.
#[test]
fn a_last_part_after_a_close_casts_no_vote() {
    let (mut setup, member) = open_transfers(3).unwrap();
    land_part(&mut setup, &member, 1..=2).unwrap();
    let last = Action::approve_part(&setup, 3..=3).unwrap().plan(&setup, &member.pubkey()).unwrap();
    land(&mut setup, &member, &Action::plain("closeReview")).unwrap();

    let refused = send_plan(&mut setup.svm, &last, &[&member]).unwrap_err();
    assert!(refused.is(ReviewError::OutOfOrder) && failed_in(&refused, &squads_builder::ID), "{refused}");
    assert_eq!(proposal_status(&setup, BATCH), Some(ACTIVE));
}

#[test]
fn a_vector_member_who_closed_the_review_reads_the_batch_again() {
    let (mut member, sends) = open_token_batch(Scoping::Open, 3).unwrap();
    approve_in_parts(&mut member, &sends, from_ref(&(1..=2)));

    let text = member.land_batch(&Action::plain("closeReview")).unwrap();
    let (multisig, voter) = (member.squads.multisig, member.squads.voter);
    assert!(text.contains(&format!("close the review of batch {BATCH} of {multisig} as {voter}")), "{text}");
    assert_eq!(review_rent(&member.squads), 0);

    let last = Action::approve_part(&member.squads, 3..=3).unwrap();
    let refused = member.plan_batch(&last).unwrap_err();
    assert!(refused.is(ReviewError::OutOfOrder) && failed_in(&refused, &squads_builder::ID), "{refused}");
    approve_in_parts(&mut member, &sends, &[1..=2, 3..=3]);
}

#[test]
fn a_member_cannot_vote_with_the_review_of_another() {
    let (mut setup, member) = open_transfers(3).unwrap();
    land_part(&mut setup, &member, 1..=2).unwrap();

    let other = setup.proposer.insecure_clone();
    setup.voter = other.pubkey();
    assert_eq!(BatchRead::of(&setup).unwrap().next_review, 1);
    assert_out_of_order(&setup, &other, 3..=3);

    land_part(&mut setup, &other, 1..=3).unwrap();
    assert_eq!(proposal_status(&setup, BATCH), Some(APPROVED));
}

/// The batch is over, so no part closes the review. The member closes it and gets the rent.
#[test]
fn a_member_gets_the_rent_back_after_a_rejection_and_a_cancellation() {
    for (vote, status) in [("reject", REJECTED), ("cancel", CANCELLED)] {
        let (mut setup, member) = open_transfers(3).unwrap();
        land_part(&mut setup, &member, 1..=2).unwrap();
        let rent = review_rent(&setup);
        assert!(rent > 0);

        let (multisig, proposer) = (spec_address(&setup.multisig), setup.proposer.insecure_clone());
        let first = match status {
            REJECTED => squads::reject(&multisig, BATCH, &spec_address(&proposer.pubkey())),
            _ => squads::approve(&multisig, BATCH, &spec_address(&proposer.pubkey())),
        };
        send(&mut setup.svm, &proposer, &[first.unwrap()], &[&proposer]).unwrap();
        land(&mut setup, &member, &Action::plain(vote)).unwrap();
        assert_eq!(proposal_status(&setup, BATCH), Some(status), "{vote}");

        let before = lamports(&setup.svm, &member.pubkey());
        let plan = land(&mut setup, &member, &Action::plain("closeReview")).unwrap();
        let fee = SIGNATURE_FEE + plan.transaction.priority_fee_lamports;
        assert_eq!(lamports(&setup.svm, &member.pubkey()), before + rent - fee, "{vote}");
        assert_eq!(review_rent(&setup), 0);
    }
}

/// A sponsor pays the fees and the rent of each part. The last part gives the rent back to it.
#[test]
fn a_sponsor_gets_the_rent_of_the_review_back() {
    let (mut member, sends) = open_token_batch(Scoping::Open, 3).unwrap();
    member.pay_relay_fee(None);
    let voter = member.squads.voter;
    let before = lamports(&member.squads.svm, &voter);

    approve_in_parts(&mut member, &sends, &[1..=2, 3..=3]);

    assert_eq!(lamports(&member.squads.svm, &voter), before);
}
