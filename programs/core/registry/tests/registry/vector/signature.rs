//! The Ed25519 verifier takes only a strict signature of its own kind.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    reason = "the helpers panic like the tests that call them"
)]

use super::*;

/// The order of the Ed25519 group, little-endian.
const GROUP_ORDER: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
];

fn signed_send() -> Result<(Setup, Vec<Instruction>), Failure> {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER)?;
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).map_err(|error| failure(format!("{error:?}")))?;
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL)?;
    let transaction = setup.signed(&plan, None)?;

    Ok((setup, transaction))
}

/// Adds the group order to the S half of the signature in the Verify data.
fn malleate(transaction: &mut [Instruction]) {
    let verify = &mut transaction[verify_position()];
    let signature = verify.data.last_chunk_mut::<64>().unwrap();
    let carry = signature[32..].iter_mut().zip(GROUP_ORDER).fold(0u16, |carry, (byte, order)| {
        let sum = u16::from(*byte) + u16::from(order) + carry;
        *byte = sum.to_le_bytes()[0];
        sum >> 8
    });
    assert_eq!(carry, 0);
}

#[test]
fn a_malleated_signature_is_refused() {
    let (mut setup, transaction) = signed_send().unwrap();
    let source = setup.wallet.system_address();
    let mut malleated = transaction.clone();
    malleate(&mut malleated);

    let failed = send(&mut setup.svm, &malleated, &[&setup.payer]).unwrap_err();
    assert_eq!(failed.error, verify_error(VectorTextError::WrongSignature), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);

    send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap();
    assert_eq!(lamports(&setup.svm, &source), 2 * SOL);
}

#[test]
fn a_verifier_of_another_kind_is_refused() {
    let (mut setup, mut transaction) = signed_send().unwrap();
    let source = setup.wallet.system_address();
    let other = MLDSA44_VERIFIER;
    setup.svm.add_program(other, include_bytes!("../../../../../target/deploy/text_mldsa44.so")).unwrap();
    let other_pause = initialize_pause(&mut setup.svm, &setup.payer, &other).unwrap();
    let pause = setup.pause;
    let verify = &mut transaction[verify_position()];
    verify.program_id = other;
    verify.accounts.iter_mut().filter(|meta| meta.pubkey == pause).for_each(|meta| meta.pubkey = other_pause);

    let failed = send(&mut setup.svm, &transaction, &[&setup.payer]).unwrap_err();

    // The ML-DSA-44 verifier reads a 2,420-byte inline signature, and the data is shorter.
    assert_eq!(failed.error, verify_error(ProgramError::InvalidInstructionData), "{failed}");
    assert_eq!(lamports(&setup.svm, &source), 3 * SOL);
}
