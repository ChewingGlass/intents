//! `chewing.glass/squads.v4.approve`: a keypair or a Vector account votes for the stored transfer.

use anchor_v2_testing::{Keypair, Signer};
use intents_planner::PlanError;
use intents_program_testing::prepare_with_output_intents;
use intents_squads::{self as squads, INITIATE, VOTE};
use intents_vector_text::VectorTextError;
use registry::RegistryError;

use super::*;
use crate::intents::spec_address;
use crate::svm::send_plan;
use crate::vector::verify_error;

#[test]
fn a_member_approves_a_transaction_that_the_message_names() {
    let (mut setup, voter) = keypair_setup(VOTE).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &voter.pubkey()).unwrap();
    let expected =
        format!("approve tx 1 of {} as {}{}\n\n", setup.multisig, setup.voter, setup.transfer_block(NOT_CHECKED));
    assert!(plan.message.contains(&expected), "{}", plan.message);

    let verified = intents_program_testing::verify(&setup.svm, &plan.transaction).unwrap();
    assert_eq!(verified.message, plan.message);

    send_plan(&mut setup.svm, &plan, &[&voter]).unwrap();
    assert_eq!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}

#[test]
fn the_planner_refuses_a_output_intent_that_the_transaction_does_not_hold() {
    let (setup, voter) = keypair_setup(VOTE).unwrap();
    let approve = vote_documents(&setup, Vote::Approve, TRANSACTION_INDEX, &voter.pubkey()).unwrap();
    let output_intent = output_intent_documents(&setup, Transfer::Static, 2 * SOL).unwrap();

    let refused = prepare_with_output_intents(
        &setup.svm,
        &approve,
        &[output_intent.as_output_intent(spec_address(&setup.vault))],
    );

    assert!(matches!(refused, Err(PlanError::OutputIntentDiffers)), "{refused:?}");
}

/// The output intent that `begin_intent` carries sends 2 SOL in its intent and its instructions, so it
/// builds, and its message form differs from the stored transaction's.
#[test]
fn begin_intent_refuses_a_output_intent_that_the_transaction_does_not_hold() {
    let (mut setup, voter) = keypair_setup(VOTE).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &voter.pubkey()).unwrap();

    let mut lying = plan.clone();
    let verify = &mut lying.transaction.instructions[plan.intents[0].verify.unwrap()].data;
    let replaced = replace_all(verify, &SOL.to_le_bytes(), &(2 * SOL).to_le_bytes());
    assert_eq!(replaced, 2);

    let failed = send_plan(&mut setup.svm, &lying, &[&voter]).unwrap_err();
    assert!(failed.is(RegistryError::OutputIntentDiffers), "{failed}");
    assert_ne!(proposal_status(&setup, TRANSACTION_INDEX), Some(APPROVED));
}

/// A stored transaction that changes after the plan gives the builder another output.
#[test]
fn begin_intent_refuses_a_transaction_that_changed_after_the_plan() {
    let (mut setup, voter) = keypair_setup(VOTE).unwrap();
    let plan = vote_plan(&setup, Vote::Approve, TRANSACTION_INDEX, &voter.pubkey()).unwrap();

    let multisig = spec_address(&setup.multisig);
    let transaction = solana(&squads::transaction_address(&multisig, TRANSACTION_INDEX).unwrap());
    let mut account = setup.svm.get_account(&transaction).unwrap();
    assert_eq!(replace_all(&mut account.data, &SOL.to_le_bytes(), &(2 * SOL).to_le_bytes()), 1);
    setup.svm.set_account(transaction, account).unwrap();

    let failed = send_plan(&mut setup.svm, &plan, &[&voter]).unwrap_err();
    assert!(failed.is(RegistryError::WrongOutputs), "{failed}");
}

/// A Vector member with `permissions` and the transfer that it proposed at the next index. A Vector
/// check refuses the raw first transaction, which holds no stored check.
fn proposing_member(permissions: u8) -> Result<Member, Failure> {
    let mut member = Member::with_permissions(Scoping::Open, permissions | INITIATE)?;
    member.propose(NEXT_INDEX)?;

    Ok(member)
}

/// The owner reads the stored transaction in the text that they sign, and the Vector account votes.
/// Anyone sends it.
#[test]
fn a_vector_member_approves_a_transaction_that_its_owner_read() {
    let mut member = proposing_member(VOTE).unwrap();
    let plan = member.vote_plan(Vote::Approve, NEXT_INDEX).unwrap();
    let text = member.text(&plan).unwrap();

    let setup = &member.squads;
    let read = format!("approve tx 2 of {} as {}{}\n\n", setup.multisig, setup.voter, setup.transfer_block(CHECKED));
    assert!(text.contains(&read), "{text}");
    assert!(Setup::fits_a_ledger(&text), "{} bytes", text.len());
    assert!(text.contains("\nValid: "), "{text}");
    assert!(text.contains("\nNetwork: "), "{text}");

    member.land(&plan).unwrap();
    assert_eq!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
}

/// A message fails once the longest message age has passed, regardless of its signature.
#[test]
fn a_vector_member_refuses_an_expired_message() {
    let mut member = proposing_member(VOTE).unwrap();
    let plan = member.vote_plan(Vote::Approve, NEXT_INDEX).unwrap();
    let instructions = member.signed(&plan).unwrap();
    member.advance_seconds(i64::from(intents_vector_text::MessageAge::DEFAULT.seconds()));

    let failed = member.send(&instructions).unwrap_err();
    assert_eq!(failed.error, verify_error(RegistryError::IntentExpired), "{failed}");
    assert_ne!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
}

/// A vote that a text edit leaves unsigned is refused, and a Vector account runs only the vote that
/// its owner signed. Each edit changes what the owner reads.
#[test]
fn a_vector_signature_binds_the_text_that_the_owner_read() {
    let mut member = proposing_member(VOTE).unwrap();
    let plan = member.vote_plan(Vote::Approve, NEXT_INDEX).unwrap();
    let text = member.text(&plan).unwrap();
    assert!(text.starts_with("chewing.glass/squads.v4.approve@2.0.1\n\n"), "{text}");

    let edits = [
        ("chewing.glass/squads.v4.approve@2.0.1", "chewing.glass/squads.v4.approve@2.0.1 altered"),
        ("transfer 1 SOL", "transfer 2 SOL"),
        (SYSTEM_TRANSFER_ID, LOOKALIKE_TRANSFER_ID),
        (CHECKED, NOT_CHECKED),
        ("Network: ", "Network: altered "),
        ("Valid: until ", "Valid: until 1970-01-01 "),
    ];

    for (original, altered) in edits {
        assert!(text.contains(original), "{original}");
        let instructions = member.signed_text(&plan, |text| text.replacen(original, altered, 1)).unwrap();

        let failed = member.send(&instructions).unwrap_err();
        assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{original}: {failed}");
        assert_ne!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
    }
}

/// A valid signature of the text by a key other than the owner's is refused.
#[test]
fn a_vector_member_refuses_another_keys_signature() {
    let mut member = proposing_member(VOTE).unwrap();
    let plan = member.vote_plan(Vote::Approve, NEXT_INDEX).unwrap();
    let text = member.text(&plan).unwrap();
    let other = Keypair::new();
    let signature = other.sign_message(text.as_bytes());
    let instructions = member
        .with_wallet(|wallet| wallet.setup().prepare(&plan, None)?.instructions(signature.as_ref(), None))
        .unwrap();

    let failed = member.send(&instructions).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    assert_ne!(proposal_status(&member.squads, NEXT_INDEX), Some(APPROVED));
}
