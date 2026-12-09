//! `chewing.glass/squads.v4.execute`: once the proposer approves, a keypair or a bunker executes the
//! stored transfer.

use anchor_v2_testing::{Keypair, Signer};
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

/// The bunker's owner reads the transfer in the text that they sign, and the bunker's vault runs it.
#[test]
fn a_bunker_executes_a_transaction_that_its_owner_read() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, EXECUTE).unwrap();
    approve_as_proposer(&mut setup).unwrap();

    let plan = vote_plan(&setup, Vote::Execute, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();
    let read =
        format!("execute tx 1 of {} as {}{}\n\n", setup.multisig, setup.voter, setup.transfer_block(NOT_CHECKED));
    assert!(call.text.contains(&read), "{}", call.text);
    assert!(Setup::fits_a_ledger(&call.text), "{} bytes", call.text.len());

    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}

/// The bunker holds the message age, so a vault that never registered its wallet lookup executes.
#[test]
fn a_bunker_without_a_wallet_lookup_executes() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, EXECUTE).unwrap();
    let addresses = bunker_call::addresses(&spec_address(&owner.pubkey())).unwrap();
    let lookup = solana(&bunker_call::wallet_lookup_address(&addresses.vault).unwrap());
    setup.svm.set_account(lookup, solana_account::Account::default()).unwrap();
    assert!(setup.svm.get_account(&lookup).is_none_or(|account| account.data.is_empty()));

    approve_as_proposer(&mut setup).unwrap();
    let plan = vote_plan(&setup, Vote::Execute, TRANSACTION_INDEX, &relayer.pubkey()).unwrap();
    let call = bunker_call(&mut setup, &plan, &owner).unwrap();

    send_signed(&mut setup, &owner, &relayer, &call, &call.text.clone()).unwrap();
    assert_eq!(lamports(&setup.svm, &setup.to), SOL);
}
