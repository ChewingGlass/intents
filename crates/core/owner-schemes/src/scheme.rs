//! The schemes as values, for host code that handles every scheme. A program serves one scheme, and
//! reads the constants of its module instead.

use crate::{ed25519, ml_dsa_44, SchemeError, SignatureLocation};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scheme {
    Ed25519,
    MlDsa44,
}

impl Scheme {
    pub const ALL: [Self; 2] = [Self::Ed25519, Self::MlDsa44];

    /// The length of the owner's key in a Vector identity, before the scope tail.
    pub const fn key_len(self) -> usize {
        match self {
            Self::Ed25519 => ed25519::KEY_LEN,
            Self::MlDsa44 => ml_dsa_44::KEY_LEN,
        }
    }

    /// What the verifier's `Expand` adds after the scope tail.
    pub const fn added_len(self) -> usize {
        match self {
            Self::Ed25519 => ed25519::ADDED_LEN,
            Self::MlDsa44 => ml_dsa_44::ADDED_LEN,
        }
    }

    pub const fn signature(self) -> SignatureLocation {
        match self {
            Self::Ed25519 => ed25519::SIGNATURE,
            Self::MlDsa44 => ml_dsa_44::SIGNATURE,
        }
    }

    /// Refuses a signature that `key` did not make over `message`. The check is the one that the
    /// verifier of the scheme runs.
    pub fn verify(self, key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), SchemeError> {
        match self {
            Self::Ed25519 => {
                let key = key.try_into().map_err(|_| SchemeError::WrongKey)?;

                ed25519::verify(key, &[message], signature)
            }
            Self::MlDsa44 => ml_dsa_44::verify_public_key(key, message, signature),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ml_dsa_44::PreparedKey;

    #[test]
    fn each_scheme_keeps_its_lengths() {
        let lengths = Scheme::ALL.map(|scheme| (scheme.key_len(), scheme.added_len(), scheme.signature()));

        assert_eq!(PreparedKey::BYTE_LEN, 20_544);
        assert_eq!(
            lengths,
            [(32, 0, SignatureLocation::Inline(64)), (1_312, 1 + 20_544, SignatureLocation::InlineOrBuffer(2_420)),]
        );
    }
}
