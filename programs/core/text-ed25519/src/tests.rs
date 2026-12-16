//! Pins the parts of Vector that `intents-vector-text` repeats, and the discriminators that clients
//! build.

use anchor_lang::Discriminator;
use intents_vector_text::flow::BEGIN_FLOW_STEP;
use intents_vector_text::vector::{
    IdentityBytes, NonceAccount, VectorHeader, ADVANCE, CLOSE, CLOSE_NONCE, IDENTITY_OFFSET, KEY_LEN_OFFSET, MIGRATE,
    PASSTHROUGH, VECTOR_SEED, WITHDRAW,
};
use intents_vector_text::VECTOR_ID;
use vector_signer::VectorInstruction;

use crate::instruction;

#[test]
fn each_discriminator_keeps_its_byte() {
    assert_eq!(instruction::Verify::DISCRIMINATOR, &[0]);
    assert_eq!(instruction::BeginFlowStep::DISCRIMINATOR, &[BEGIN_FLOW_STEP]);
    assert_eq!(instruction::InitializePause::DISCRIMINATOR, &[0x80]);
    assert_eq!(instruction::Pause::DISCRIMINATOR, &[0x81]);
    assert_eq!(instruction::Unpause::DISCRIMINATOR, &[0x82]);
    assert_eq!(instruction::SetPauseAuthority::DISCRIMINATOR, &[0x83]);
    assert_eq!(instruction::SetPauseAdmin::DISCRIMINATOR, &[0x84]);
}

#[test]
#[allow(clippy::as_conversions, reason = "Vector defines a repr(u8) wire discriminator")]
fn the_vector_tags_are_the_signer_crate_tags() {
    let tags = [
        (ADVANCE, VectorInstruction::Advance),
        (PASSTHROUGH, VectorInstruction::Passthrough),
        (WITHDRAW, VectorInstruction::Withdraw),
        (CLOSE, VectorInstruction::Close),
        (CLOSE_NONCE, VectorInstruction::CloseNonce),
        (MIGRATE, VectorInstruction::Migrate),
    ];

    assert!(tags.iter().all(|(tag, instruction)| *tag == *instruction as u8));
    assert_eq!(VECTOR_SEED, vector_signer::VECTOR_SEED);
    assert_eq!(VECTOR_ID, vector_signer::ID);
    assert_eq!((IDENTITY_OFFSET, KEY_LEN_OFFSET), (vector_interface::IDENTITY, vector_interface::KEY_LEN));
}

#[test]
fn the_vector_layouts_read_as_the_signer_crate_reads_them() {
    let data: alloc::vec::Vec<u8> = (0..200u8).collect();
    let ours = VectorHeader::read(&data).ok();
    let theirs = vector_signer::VectorAccount::load_unchecked(&data).ok();
    let (Some(ours), Some(theirs)) = (ours, theirs) else { panic!("a header reads from 200 bytes") };

    assert_eq!((ours.nonce, ours.seed, ours.verifier), (theirs.nonce, theirs.seed, theirs.verifier));
    assert_eq!((ours.bump, ours.system_bump), (theirs.bump, theirs.system_bump));
    assert_eq!(
        IdentityBytes::read(&data).map(|identity| identity.key),
        vector_interface::key_and_added(&data).map(|both| both.0)
    );

    let lane = data.get(..72).unwrap_or_default();
    let ours = NonceAccount::read(lane).ok();
    let theirs = vector_signer::NonceAccount::load_unchecked(lane).ok();
    assert_eq!(ours.map(|lane| (lane.nonce, lane.vector)), theirs.map(|lane| (lane.nonce, lane.vector)));
}
