//! Ed25519 owners. The identity is the 32-byte key, and a signature is 64 bytes.
//! The check is RFC 8032 strict, so a signature has one encoding.

use solana_address::Address;

use crate::{SchemeError, SignatureLocation};

pub const KEY_LEN: usize = 32;
pub const SIGNATURE_LEN: usize = 64;
pub const SIGNATURE: SignatureLocation = SignatureLocation::Inline(SIGNATURE_LEN);
/// The verifier's `Expand` adds nothing to an Ed25519 identity.
pub const ADDED_LEN: usize = 0;

/// `message` is the signed message in parts, which the check reads in order as one message.
pub fn verify(key: &[u8; KEY_LEN], message: &[&[u8]], signature: &[u8]) -> Result<(), SchemeError> {
    let signature = <&[u8; SIGNATURE_LEN]>::try_from(signature).map_err(|_| SchemeError::WrongSignature)?;

    brine_ed25519::verify_strict(&Address::new_from_array(*key), signature, message)
        .map_err(|_| SchemeError::WrongSignature)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 8032, section 7.1, test 2: the one-byte message `0x72`.
    const KEY: [u8; 32] = [
        0x3d, 0x40, 0x17, 0xc3, 0xe8, 0x43, 0x89, 0x5a, 0x92, 0xb7, 0x0a, 0xa7, 0x4d, 0x1b, 0x7e, 0xbc, 0x9c, 0x98,
        0x2c, 0xcf, 0x2e, 0xc4, 0x96, 0x8c, 0xc0, 0xcd, 0x55, 0xf1, 0x2a, 0xf4, 0x66, 0x0c,
    ];
    const SIGNATURE: [u8; 64] = [
        0x92, 0xa0, 0x09, 0xa9, 0xf0, 0xd4, 0xca, 0xb8, 0x72, 0x0e, 0x82, 0x0b, 0x5f, 0x64, 0x25, 0x40, 0xa2, 0xb2,
        0x7b, 0x54, 0x16, 0x50, 0x3f, 0x8f, 0xb3, 0x76, 0x22, 0x23, 0xeb, 0xdb, 0x69, 0xda, 0x08, 0x5a, 0xc1, 0xe4,
        0x3e, 0x15, 0x99, 0x6e, 0x45, 0x8f, 0x36, 0x13, 0xd0, 0xf1, 0x1d, 0x8c, 0x38, 0x7b, 0x2e, 0xae, 0xb4, 0x30,
        0x2a, 0xee, 0xb0, 0x0d, 0x29, 0x16, 0x12, 0xbb, 0x0c, 0x00,
    ];

    #[test]
    fn the_rfc_8032_vector_verifies_in_one_part_or_several() {
        assert_eq!(verify(&KEY, &[&[0x72]], &SIGNATURE), Ok(()));
        assert_eq!(verify(&KEY, &[&[], &[0x72], &[]], &SIGNATURE), Ok(()));
    }

    #[test]
    fn another_message_key_or_signature_fails() {
        let mut flipped = SIGNATURE;
        flipped[0] ^= 1;
        let mut other_key = KEY;
        other_key[0] ^= 1;

        assert_eq!(verify(&KEY, &[&[0x73]], &SIGNATURE), Err(SchemeError::WrongSignature));
        assert_eq!(verify(&KEY, &[&[0x72]], &flipped), Err(SchemeError::WrongSignature));
        assert_eq!(verify(&other_key, &[&[0x72]], &SIGNATURE), Err(SchemeError::WrongSignature));
    }

    #[test]
    fn a_signature_of_another_length_fails() {
        let longer = [&SIGNATURE[..], &[0]].concat();

        assert_eq!(verify(&KEY, &[&[0x72]], &SIGNATURE[..63]), Err(SchemeError::WrongSignature));
        assert_eq!(verify(&KEY, &[&[0x72]], &longer), Err(SchemeError::WrongSignature));
    }

    #[test]
    fn the_host_scheme_runs_this_check() {
        assert_eq!(crate::Scheme::Ed25519.verify(&KEY, &[0x72], &SIGNATURE), Ok(()));
        assert_eq!(crate::Scheme::Ed25519.verify(&KEY, &[0x73], &SIGNATURE), Err(SchemeError::WrongSignature));
        assert_eq!(crate::Scheme::Ed25519.verify(&KEY[..31], &[0x72], &SIGNATURE), Err(SchemeError::WrongKey));
    }
}
