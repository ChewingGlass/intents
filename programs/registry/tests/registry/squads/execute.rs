//! `chewing.glass/squads.v4.execute`: once the proposer approves, a keypair or a Vector account executes the
//! stored transfer.

use anchor_v2_testing::Signer;
use sdp_intents_squads::EXECUTE;

use super::*;
use crate::svm::send_plan;

#[test]
fn a_member_executes_a_transaction_that_the_message_names() {
    let (mut setup, executor) = keypair_setup(EXECUTE).unwrap();
    approve_as_proposer(&mut setup).unwrap();

    let plan = vote_plan(&setup, Vote::Execute, TRANSACTION_INDEX, &executor.pubkey()).unwrap();
    let expected =
        format!("execute tx 1 of {} as {}{}\n\n", setup.multisig, setup.voter, setup.transfer_block(NOT_CHECKED));
    assert!(plan.message.contains(&expected), "{}", plan.message);

    send_plan(&mut setup.svm, &plan, &[&executor]).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}

/// The owner reads the transfer in the text that they sign, and the Vector account runs it. A Vector
/// check refuses the raw first transaction, so the account proposes and approves a stored one.
#[test]
fn a_vector_member_executes_a_transaction_that_its_owner_read() {
    let mut member = Member::new(Scoping::Open).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();

    let plan = member.vote_plan(Vote::Execute, NEXT_INDEX).unwrap();
    let text = member.text(&plan).unwrap();
    let setup = &member.squads;
    let read = format!("execute tx 2 of {} as {}{}\n\n", setup.multisig, setup.voter, setup.transfer_block(CHECKED));
    assert!(text.contains(&read), "{text}");
    assert!(Setup::fits_a_ledger(&text), "{} bytes", text.len());

    member.land(&plan).unwrap();
    assert_eq!(member.transferred(), SOL);
}
