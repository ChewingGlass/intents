use base64::Engine as _;
use serde::{Deserialize, Serialize};

use intents_check_call::vector::VectorPrograms;
use intents_client::json::{base58, from_base58};
use intents_owner_schemes::{ml_dsa_44, Scheme as OwnerScheme};
use intents_spec::Address;

use crate::ServiceError;

use super::refused;

/// The signature scheme of a wallet's owner. The request names the owner as the public key in the
/// encoding of its scheme: Base58 for Ed25519 and Base64 for ML-DSA-44.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) enum Scheme {
    #[default]
    Ed25519,
    MlDsa44,
}

impl Scheme {
    /// The scheme's lengths and its check, as the verifier of the scheme reads them.
    pub(super) fn owner(self) -> OwnerScheme {
        match self {
            Self::Ed25519 => OwnerScheme::Ed25519,
            Self::MlDsa44 => OwnerScheme::MlDsa44,
        }
    }

    pub(super) fn verifier(self, programs: &VectorPrograms) -> Address {
        programs.verifier(self.owner())
    }

    pub(super) fn of_verifier(programs: &VectorPrograms, verifier: &Address) -> Option<Self> {
        [Self::Ed25519, Self::MlDsa44].into_iter().find(|scheme| &scheme.verifier(programs) == verifier)
    }

    pub(super) fn parse_key(self, text: &str) -> Result<Vec<u8>, ServiceError> {
        match self {
            Self::Ed25519 => from_base58(text)
                .map(|address| address.0.to_vec())
                .ok_or_else(|| refused("an Ed25519 owner is a base58 public key")),
            Self::MlDsa44 => base64::engine::general_purpose::STANDARD
                .decode(text)
                .ok()
                .filter(|key| key.len() == ml_dsa_44::KEY_LEN)
                .ok_or_else(|| refused("an ML-DSA-44 owner is a base64 public key of 1,312 bytes")),
        }
    }

    pub(super) fn key_text(self, key: &[u8]) -> String {
        match (self, <[u8; 32]>::try_from(key)) {
            (Self::Ed25519, Ok(key)) => base58(&Address(key)),
            _ => base64::engine::general_purpose::STANDARD.encode(key),
        }
    }
}
