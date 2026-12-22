//! Two approved implementations of `token.transfer` that render one sentence: `system.token.transfer`
//! and a lookalike under another name. A nested intent's text names its implementation, so the
//! registry renders another text for each, and a signature over one does not authorize the other.

use anchor_v2_testing::Signer;
use intents_squads::{INITIATE, VOTE};

use super::checked::Compact;
use super::*;
use crate::svm::send_plan;
use crate::vector::verify_error;

/// The registry's part of a signed text, before the network and the nonce.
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

/// The proposal of `transfer` by a Vector member, which pays the registry's rent.
fn vector_proposal(member: &mut Member, transfer: Transfer) -> Result<Plan, Failure> {
    let fee_payer = member.payer().pubkey();
    let options = ProposalOptions { registry_rent_payer: Some(fee_payer), ..ProposalOptions::default() };

    propose_transfer(&member.squads, &fee_payer, transfer, &options)
}

/// The texts of `honest` and `lookalike` differ in the id line, so a signature over one text fails
/// for the lookalike's instructions, and so does the lookalike's text with the honest id.
fn assert_signature_binds_the_id(member: &mut Member, honest: &Plan, lookalike: &Plan) -> Result<(), Failure> {
    let signed = member.text(honest)?;
    let other = member.text(lookalike)?;
    assert_eq!(intent_part(&other), intent_part(&signed).replacen(SYSTEM_TRANSFER_ID, LOOKALIKE_TRANSFER_ID, 1));

    for text in [signed.clone(), other.replacen(LOOKALIKE_TRANSFER_ID, SYSTEM_TRANSFER_ID, 1)] {
        let instructions = member.signed_text(lookalike, |_| text.clone())?;
        let failed = member.send(&instructions).err().ok_or_else(|| failure("the lookalike ran".to_owned()))?;
        assert_eq!(failed.error, verify_error(intents_vector_text::VectorTextError::WrongSignature), "{failed}");
    }

    Ok(())
}

/// The owner signs the proposal of `system.token.transfer`. The registry renders the lookalike's
/// text from the stated intent's own documents, so the signed text fails for the lookalike. The
/// test also signs the lookalike's own text with the honest id, which differs from the registry's
/// text only in that id.
#[test]
fn a_proposal_signature_does_not_authorize_a_lookalike_transfer() {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE).unwrap();
    let honest = vector_proposal(&mut member, Transfer::Static).unwrap();
    let lookalike = vector_proposal(&mut member, Transfer::Lookalike).unwrap();

    assert_signature_binds_the_id(&mut member, &honest, &lookalike).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), None);

    member.land(&honest).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(ACTIVE));
}

/// The stored `execute` holds the intent of `system.token.transfer`, and the lookalike's `execute`
/// differs. The planner refuses a vote that names the lookalike's, and the vote with the honest one
/// lands.
#[test]
fn a_vote_cannot_name_a_lookalike_of_the_stored_intent() {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE | VOTE).unwrap();
    let lookalike = vector_proposal(&mut member, Transfer::Lookalike).unwrap();
    let lookalike = Compact::of_plan(&lookalike).unwrap();
    member.propose(NEXT_INDEX).unwrap();

    let voter = member.payer().pubkey();
    let documents = vote_documents(&member.squads, Vote::Approve, NEXT_INDEX, &voter).unwrap();
    let refused = prepare_for_voter(&member.squads, &documents, &[lookalike.execute_data().unwrap().to_vec()]);
    assert!(refused.is_err_and(|failed| failed.error.contains("NestedCallDiffers")));
    assert_ne!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));

    let honest = vote_plan(&member.squads, Vote::Approve, NEXT_INDEX, &voter).unwrap();
    member.land(&honest).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
}

/// The text of a vote on a proposed lookalike names the lookalike.
#[test]
fn a_vote_on_a_proposed_lookalike_names_it() {
    let (mut setup, member) = keypair_setup(INITIATE | VOTE).unwrap();
    let plan = propose_plan_of(&setup, &member.pubkey(), Transfer::Lookalike).unwrap();
    send_plan(&mut setup.svm, &plan, &[&member]).unwrap();

    let vote = vote_plan(&setup, Vote::Approve, NEXT_INDEX, &member.pubkey()).unwrap();
    assert!(vote.message.contains(LOOKALIKE_TRANSFER_ID), "{}", vote.message);
    send_plan(&mut setup.svm, &vote, &[&member]).unwrap();
    assert_eq!(proposal_status(&setup, NEXT_INDEX), Some(APPROVED));
}
