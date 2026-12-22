//! `chewing.glass/squads.v4.execute`: once the proposer approves, a keypair or a Vector account executes the
//! stored transfer.

use anchor_v2_testing::Signer;
use intents_squads::EXECUTE;

use super::*;
use crate::svm::send_plan;

#[test]
fn a_member_executes_a_transaction_that_stores_no_execute() {
    let (mut setup, executor) = keypair_setup(EXECUTE).unwrap();
    approve_as_proposer(&mut setup).unwrap();

    let plan = vote_plan(&setup, Vote::Execute, TRANSACTION_INDEX, &executor.pubkey()).unwrap();
    let expected = format!("\n\nexecute tx 1 of {} as {}\n", setup.multisig, setup.voter);
    assert!(plan.message.contains(&expected) && !plan.message.contains(NOT_CHECKED), "{}", plan.message);

    send_plan(&mut setup.svm, &plan, &[&executor]).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}

/// The vault's first transaction is a raw transfer, which no Vector member can approve. The proposer
/// approves it, and the text of the execution names it by its index.
#[test]
fn a_vector_member_executes_an_approved_transaction_that_stores_no_execute() {
    let mut member = Member::new(Scoping::Open).unwrap();
    approve_as_proposer(&mut member.squads).unwrap();

    let plan = member.vote_plan(Vote::Execute, TRANSACTION_INDEX).unwrap();
    let text = member.text(&plan).unwrap();
    let setup = &member.squads;
    let read = format!("\n\nexecute tx 1 of {} as {}\n\n", setup.multisig, setup.voter);
    assert!(text.contains(&read), "{text}");
    assert!(Setup::fits_a_ledger(&text), "{} bytes", text.len());

    member.land(&plan).unwrap();
    assert_eq!(member.transferred(), SOL);
}
