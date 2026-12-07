//! The seeds of the registry program's accounts, and the names that it accepts. A program that
//! reads a version account checks with `version_seeds` that the registry wrote it at the address
//! of its document's id.

use crate::wire::{DocumentIdV1, DocumentKind};
use crate::Address;

/// `RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky`.
pub const REGISTRY_PROGRAM: Address = Address([
    6, 80, 140, 185, 97, 17, 64, 6, 239, 197, 219, 248, 75, 207, 199, 241, 198, 102, 20, 255, 208, 205, 75, 90, 162,
    211, 162, 71, 45, 146, 86, 62,
]);

/// A version account holds an 8-byte discriminator, the version, and the publish slot, then the
/// document.
pub const VERSION_HEADER_LEN: usize = 8 + 6 + 8;

pub const CONFIG_SEED: &[u8] = b"config";
pub const ORGANIZATION_SEED: &[u8] = b"org";
pub const INDEX_SEED: &[u8] = b"index";
pub const BUFFER_SEED: &[u8] = b"buffer";
pub const INTERFACE_SEED: &[u8] = b"interface";
pub const IMPLEMENTATION_SEED: &[u8] = b"implementation";
pub const CIRCUIT_SEED: &[u8] = b"circuit";
/// The registry's guard snapshot of one payer. `verify_intent` creates it before a span and
/// `assert_intent` closes it after the span, in the same transaction.
pub const SNAPSHOT_SEED: &[u8] = b"snapshot";

/// The Anchor discriminator of `assert_intent`, which takes no arguments.
pub const ASSERT_INTENT: [u8; 8] = [138, 143, 152, 190, 131, 250, 66, 189];
/// The Anchor discriminator of `label_bunker_vault`, which the bunker's `open` calls.
pub const LABEL_BUNKER_VAULT: [u8; 8] = [47, 96, 206, 145, 97, 59, 180, 32];

/// The seeds of the version account of `id`, before the bump. An intent has no version account.
pub fn version_seeds(kind: DocumentKind, id: &DocumentIdV1) -> Option<[&[u8]; 6]> {
    let seed = match kind {
        DocumentKind::Interface => INTERFACE_SEED,
        DocumentKind::Implementation => IMPLEMENTATION_SEED,
        DocumentKind::Circuit => CIRCUIT_SEED,
        DocumentKind::Intent => return None,
    };

    Some([seed, &id.publisher.0, &id.name_hash, &id.version.major.0, &id.version.minor.0, &id.version.patch.0])
}

/// Whether `part` can be the organization or the name of an id: not empty, and only letters,
/// digits, `.`, `-`, and `_`.
pub fn is_id_part(part: &[u8]) -> bool {
    !part.is_empty() && part.iter().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    #[test]
    fn each_discriminator_is_the_hash_of_its_instruction_name() {
        let discriminator = |name: &str| Sha256::digest(format!("global:{name}")).get(..8).map(<[u8]>::to_vec);

        assert_eq!(discriminator("assert_intent"), Some(super::ASSERT_INTENT.to_vec()));
        assert_eq!(discriminator("label_bunker_vault"), Some(super::LABEL_BUNKER_VAULT.to_vec()));
    }
}
