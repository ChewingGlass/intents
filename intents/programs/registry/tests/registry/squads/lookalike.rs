//! Two approved implementations of `token.transfer` that render one sentence: `system.token.transfer`
//! and a lookalike under another name. A nested intent's text names its implementation, so the
//! registry renders another text for each, and a signature over one does not authorize the other.

use anchor_v2_testing::{Keypair, Signer};
use registry::RegistryError;
use sdp_intents_squads::{INITIATE, VOTE};

use super::*;
use crate::svm::send_plan;

/// The registry's part of a bunker text, before the network and the bunker's own lines.
fn intent_part(text: &str) -> &str {
    text.split("\nNetwork: ").next().unwrap_or(text)
}

/// The two proposals differ only in the id line of the nested intent.
#[test]
fn a_lookalike_transfer_renders_another_proposal_text() {
    let (setup, proposer) = keypair_setup(INITIATE).unwrap();

    let honest = propose_plan_of(&setup, &proposer.pubkey(), Transfer::Static).unwrap();
    let lookalike = propose_plan_of(&setup, &proposer.pubkey(), Transfer::Lookalike).unwrap();

    assert_ne!(honest.message, lookalike.message);
    assert_eq!(lookalike.message, honest.message.replacen(SYSTEM_TRANSFER_ID, LOOKALIKE_TRANSFER_ID, 1));
    assert!(lookalike.message.contains(&format!("\n  {LOOKALIKE_TRANSFER_ID}\n  transfer 1 SOL from ")));
}

/// The owner signs the proposal of `system.token.transfer`. The registry renders the lookalike's
/// text from the stated intent's own documents, so the signed text fails for the lookalike. The
/// bunker's commitment differs between the calls too, so the test also signs the lookalike's own
/// text with the honest id, which differs from the registry's text only in that id.
#[test]
fn a_proposal_signature_does_not_authorize_a_lookalike_transfer() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, INITIATE).unwrap();

    let signed = propose_plan_of(&setup, &relayer.pubkey(), Transfer::Static).unwrap();
    let signed = bunker_call(&mut setup, &signed, &owner).unwrap();
    let lookalike = propose_plan_of(&setup, &relayer.pubkey(), Transfer::Lookalike).unwrap();
    let lookalike = bunker_call(&mut setup, &lookalike, &owner).unwrap();
    assert_eq!(
        intent_part(&lookalike.text),
        intent_part(&signed.text).replacen(SYSTEM_TRANSFER_ID, LOOKALIKE_TRANSFER_ID, 1)
    );

    for text in [signed.text.clone(), lookalike.text.replacen(LOOKALIKE_TRANSFER_ID, SYSTEM_TRANSFER_ID, 1)] {
        let failed = send_signed(&mut setup, &owner, &relayer, &lookalike, &text).unwrap_err();
        assert!(failed.is(RegistryError::WrongAuthorization), "{failed}");
    }

    assert_eq!(proposal_status(&setup, NEXT_INDEX), None);

    send_signed(&mut setup, &owner, &relayer, &signed, &signed.text.clone()).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(ACTIVE));
}

/// The stored transaction is a bare transfer, so both implementations build what it holds and
/// either is a witness. The witness's id line tells the owner which one the registry checked.
#[test]
fn an_approval_signature_does_not_authorize_a_lookalike_witness() {
    let owner = Keypair::new();
    let (mut setup, relayer) = bunker_setup(&owner, VOTE).unwrap();

    let signed = vote_plan_of(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey(), Transfer::Static).unwrap();
    let signed = bunker_call(&mut setup, &signed, &owner).unwrap();
    let lookalike =
        vote_plan_of(&setup, Vote::Approve, TRANSACTION_INDEX, &relayer.pubkey(), Transfer::Lookalike).unwrap();
    let lookalike = bunker_call(&mut setup, &lookalike, &owner).unwrap();
    assert_eq!(
        intent_part(&lookalike.text),
        intent_part(&signed.text).replacen(SYSTEM_TRANSFER_ID, LOOKALIKE_TRANSFER_ID, 1)
    );

    for text in [signed.text.clone(), lookalike.text.replacen(LOOKALIKE_TRANSFER_ID, SYSTEM_TRANSFER_ID, 1)] {
        let failed = send_signed(&mut setup, &owner, &relayer, &lookalike, &text).unwrap_err();
        assert!(failed.is(RegistryError::WrongAuthorization), "{failed}");
    }

    assert_ne!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));

    send_signed(&mut setup, &owner, &relayer, &signed, &signed.text.clone()).unwrap();
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}

/// A keypair member's plan of the lookalike lands, so the lookalike is a valid witness and only the
/// text tells the two apart.
#[test]
fn a_member_approves_with_a_lookalike_witness() {
    let (mut setup, voter) = keypair_setup(VOTE).unwrap();
    let plan = vote_plan_of(&setup, Vote::Approve, TRANSACTION_INDEX, &voter.pubkey(), Transfer::Lookalike).unwrap();
    assert!(plan.message.contains(LOOKALIKE_TRANSFER_ID), "{}", plan.message);

    send_plan(&mut setup.svm, &plan, &[&voter]).unwrap();
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}
