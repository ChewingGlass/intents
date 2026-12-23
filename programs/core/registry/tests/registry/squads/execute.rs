//! `chewing.glass/squads.v4.execute`: once the proposer approves, a keypair or a Vector account executes the
//! stored transfer.

use anchor_v2_testing::Signer;
use intents_squads::EXECUTE;
use registry::RegistryError;

use super::*;
use crate::svm::send_plan;

#[test]
fn a_member_executes_a_transaction_that_stores_no_execute() {
    let (mut setup, executor) = keypair_setup(EXECUTE).unwrap();
    approve_as_proposer(&mut setup).unwrap();

    let plan = vote_plan(&setup, Vote::Execute, TRANSACTION_INDEX, &executor.pubkey()).unwrap();
    let expected = format!("\n\nexecute tx 1 of {} as {}{UNKNOWN}", setup.multisig, setup.voter);
    assert!(plan.message.contains(&expected) && plan.message.contains(NOT_CHECKED), "{}", plan.message);

    send_plan(&mut setup.svm, &plan, &[&executor]).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}

/// The owner reads the transfer in the text that they sign, as in the approval.
#[test]
fn a_vector_member_executes_a_transaction_that_its_owner_read() {
    let mut member = Member::new(Scoping::Open).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();

    let plan = member.vote_plan(Vote::Execute, NEXT_INDEX).unwrap();
    let text = member.text(&plan).unwrap();
    let setup = &member.squads;
    let read = format!("\n\nexecute tx 2 of {} as {}{}\n\n", setup.multisig, setup.voter, setup.transfer_block());
    assert!(text.contains(&read), "{text}");
    assert!(Setup::fits_a_ledger(&text), "{} bytes", text.len());

    member.land(&plan).unwrap();
    assert_eq!(member.transferred(), SOL);
}

/// The owner signs the text of a 1 SOL transfer. Then the stored transaction holds 2 SOL.
#[test]
fn a_vector_member_executes_only_the_intent_that_the_text_states() {
    let mut member = Member::new(Scoping::Open).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    member.vote(Vote::Approve, NEXT_INDEX).unwrap();
    let plan = member.vote_plan(Vote::Execute, NEXT_INDEX).unwrap();
    let signed = member.signed(&plan).unwrap();

    let address = solana(&squads::transaction_address(&spec_address(&member.squads.multisig), NEXT_INDEX).unwrap());
    let mut account = member.squads.svm.get_account(&address).unwrap();
    assert_eq!(replace_all(&mut account.data, &SOL.to_le_bytes(), &(2 * SOL).to_le_bytes()), 1);
    member.squads.svm.set_account(address, account).unwrap();

    let refused = member.send(&signed).unwrap_err();
    assert!(refused.is(RegistryError::WrongOutputs), "{refused}");
    assert_eq!(member.transferred(), 0);
}
