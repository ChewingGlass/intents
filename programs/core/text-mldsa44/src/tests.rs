//! Pins the discriminators that clients build. `text-ed25519` pins the parts of Vector that
//! `intents-vector-text` repeats.

use anchor_lang::Discriminator;
use intents_spec::registry::{CHECK_DIRECT_V1, CHECK_RENDER_V1};

use crate::instruction;

#[test]
fn each_discriminator_keeps_its_byte() {
    assert_eq!(instruction::Verify::DISCRIMINATOR, &[0]);
    assert_eq!(instruction::InitializePause::DISCRIMINATOR, &[0x80]);
    assert_eq!(instruction::Pause::DISCRIMINATOR, &[0x81]);
    assert_eq!(instruction::Unpause::DISCRIMINATOR, &[0x82]);
    assert_eq!(instruction::SetPauseAuthority::DISCRIMINATOR, &[0x83]);
    assert_eq!(instruction::SetPauseAdmin::DISCRIMINATOR, &[0x84]);
    assert_eq!(instruction::OpenSignatureBuffer::DISCRIMINATOR, &[0x85]);
    assert_eq!(instruction::WriteSignatureBuffer::DISCRIMINATOR, &[0x86]);
    assert_eq!(instruction::CloseSignatureBuffer::DISCRIMINATOR, &[0x87]);
}

/// The verifier calls these registry instructions. The registry keeps them for the life of every
/// frozen verifier.
#[test]
fn the_registry_checks_keep_their_discriminators() {
    assert_eq!(CHECK_RENDER_V1, [63, 2, 176, 116, 207, 127, 166, 18]);
    assert_eq!(CHECK_DIRECT_V1, [39, 123, 146, 141, 218, 98, 39, 186]);
}

#[test]
fn the_expansion_is_one_return_at_a_time() {
    assert_eq!(pinocchio::cpi::MAX_RETURN_DATA, vector_interface::EXPAND_LEN);
}

mod wallet_signatures {
    use alloc::vec;
    use alloc::vec::Vec;

    use intents_owner_schemes::ml_dsa_44::{PreparedKey, VerifyingKey};
    use serde_json::Value;
    use text_verifier::SignatureScheme;

    use crate::scheme::MlDsa44Text;
    use crate::PREPARED_KEY_PADDING;

    /// The padding starts at byte 3, so the prepared key after it is 4-byte aligned.
    const PADDING_START: usize = 3;

    fn unhex(text: &str) -> Vec<u8> {
        text.as_bytes()
            .chunks(2)
            .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    /// The host prepares the key of the wallet signer. The scheme of the program reads that key and
    /// checks the signatures that the signer made with Noble.
    #[test]
    fn a_key_that_the_host_prepares_verifies_the_wallet_signatures() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../packages/owner-keys/src/signers/fixtures/ml-dsa-44-signatures.json"
        ))
        .unwrap();
        let public_key = unhex(fixture["publicKey"].as_str().unwrap());
        let added_len = PREPARED_KEY_PADDING.len() + PreparedKey::BYTE_LEN;
        let mut words = vec![0u32; (PADDING_START + added_len).div_ceil(4)];
        let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut words);
        let added = &mut bytes[PADDING_START..PADDING_START + added_len];
        let host_key = VerifyingKey::<false>::ref_from_bytes(&public_key).unwrap().prepare();
        added[PREPARED_KEY_PADDING.len()..].copy_from_slice(host_key.as_bytes());
        let added = &*added;

        assert!(MlDsa44Text::expand(&public_key, added).is_ok());
        let key = MlDsa44Text::public_key(&public_key, added).unwrap();
        let entries = fixture["signed"].as_array().unwrap();
        assert_eq!(entries.len(), 2);

        for entry in entries {
            let text = entry["text"].as_str().unwrap().as_bytes();
            let signature = unhex(entry["signature"].as_str().unwrap());

            assert!(MlDsa44Text::verify(key, &[text], &signature).is_ok());
            assert!(MlDsa44Text::verify(key, &[text, b"."], &signature).is_err());
        }
    }
}
