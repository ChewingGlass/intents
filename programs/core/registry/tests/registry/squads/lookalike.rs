//! Two approved implementations of `token.transfer` that render one sentence: `system.token.transfer`
//! and a lookalike under another name. A nested intent's text names its implementation, so the
//! registry renders another text for each, and a signature over one does not authorize the other.

use anchor_v2_testing::Signer;
use intents_squads::{INITIATE, VOTE};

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

/// The stored transaction holds the check of `system.token.transfer`, so the lookalike builds the
/// same instructions and is no output intent. The planner refuses it, and the honest output intent lands.
#[test]
fn a_stored_check_refuses_a_lookalike_output_intent() {
    let mut member = Member::with_permissions(Scoping::Open, INITIATE | VOTE).unwrap();
    member.propose(NEXT_INDEX).unwrap();
    let fee_payer = member.payer().pubkey();

    let refused = vote_plan_of(&member.squads, Vote::Approve, NEXT_INDEX, &fee_payer, Transfer::Lookalike);
    assert!(refused.is_err_and(|failed| failed.error.contains("OutputIntentDiffers")));
    assert_ne!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));

    let honest = vote_plan_of(&member.squads, Vote::Approve, NEXT_INDEX, &fee_payer, Transfer::Static).unwrap();
    member.land(&honest).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
}

/// A keypair member's plan of the lookalike lands, so the lookalike is a valid output intent and only the
/// text tells the two apart.
#[test]
fn a_member_approves_with_a_lookalike_output_intent() {
    let (mut setup, voter) = keypair_setup(VOTE).unwrap();
    let plan = vote_plan_of(&setup, Vote::Approve, TRANSACTION_INDEX, &voter.pubkey(), Transfer::Lookalike).unwrap();
    assert!(plan.message.contains(LOOKALIKE_TRANSFER_ID), "{}", plan.message);

    send_plan(&mut setup.svm, &plan, &[&voter]).unwrap();
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}
