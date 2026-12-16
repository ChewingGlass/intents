//! Pins the discriminators that clients build. `text-ed25519` pins the parts of Vector that
//! `intents-vector-text` repeats.

use anchor_lang::Discriminator;
use intents_vector_text::flow::BEGIN_FLOW_STEP;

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
    assert_eq!(instruction::OpenSignatureBuffer::DISCRIMINATOR, &[0x85]);
    assert_eq!(instruction::WriteSignatureBuffer::DISCRIMINATOR, &[0x86]);
    assert_eq!(instruction::CloseSignatureBuffer::DISCRIMINATOR, &[0x87]);
}

#[test]
fn the_expansion_is_one_return_at_a_time() {
    assert_eq!(pinocchio::cpi::MAX_RETURN_DATA, vector_interface::EXPAND_LEN);
}
