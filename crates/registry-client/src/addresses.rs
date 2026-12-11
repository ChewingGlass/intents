//! The program addresses of the registry's accounts, from the seeds that the registry derives
//! them with.

use sha2::{Digest as _, Sha256};

use sdp_intents_spec::registry::{BUFFER_SEED, CONFIG_SEED, INDEX_SEED, ORGANIZATION_SEED};
use sdp_intents_spec::scratch::INTENT_SCRATCH_SEED;
use sdp_intents_spec::wire::{DocumentIdV1, DocumentKind, SemverV1};
use sdp_intents_spec::Address;

use crate::{RegistryError, REGISTRY_PROGRAM};

/// The SHA-256 of a name, which every seed and document id uses in place of the name.
pub fn name_hash(name: &str) -> [u8; 32] {
    Sha256::digest(name.as_bytes()).into()
}

/// `BPFLoaderUpgradeab1e11111111111111111111111`, which owns each upgradeable program's data.
pub const UPGRADEABLE_LOADER: Address = Address([
    2, 168, 246, 145, 78, 136, 161, 176, 226, 16, 21, 62, 247, 99, 174, 43, 0, 194, 185, 61, 22, 193, 36, 210, 192, 83,
    122, 16, 4, 128, 0, 0,
]);

pub fn config_address() -> Result<Address, RegistryError> {
    find(&[CONFIG_SEED])
}

/// The account that names the definition pause authority.
pub fn definition_pause_address() -> Result<Address, RegistryError> {
    find(&[b"definition-pause"])
}

/// The registry's program data, which names its upgrade authority.
pub fn program_data_address() -> Result<Address, RegistryError> {
    find_program_address(&[&REGISTRY_PROGRAM.0], &UPGRADEABLE_LOADER)
}

pub fn organization_address(name: &str) -> Result<Address, RegistryError> {
    find(&[ORGANIZATION_SEED, &name_hash(name)])
}

pub fn index_address(
    kind: DocumentKind,
    organization: &Address,
    name_hash: &[u8; 32],
) -> Result<Address, RegistryError> {
    find(&[INDEX_SEED, &[kind.into()], &organization.0, name_hash])
}

pub fn version_address(
    kind: DocumentKind,
    organization: &Address,
    name_hash: &[u8; 32],
    version: &SemverV1,
) -> Result<Address, RegistryError> {
    let id = DocumentIdV1 { publisher: *organization, name_hash: *name_hash, version: *version };

    sdp_intents_engine::version_address(kind, &id).ok_or(RegistryError::NoAddress)
}

pub fn buffer_address(writer: &Address, buffer_id: u32) -> Result<Address, RegistryError> {
    find(&[BUFFER_SEED, &writer.0, &buffer_id.to_le_bytes()])
}

/// The intent scratch account of `payer`, which a begin call creates and `end_intent` closes.
pub fn scratch_address(payer: &Address) -> Result<Address, RegistryError> {
    find(&[INTENT_SCRATCH_SEED, &payer.0])
}

fn find(seeds: &[&[u8]]) -> Result<Address, RegistryError> {
    find_program_address(seeds, &REGISTRY_PROGRAM)
}

/// The program address of `seeds` under `program`, with the first bump that puts it off the curve.
pub fn find_program_address(seeds: &[&[u8]], program: &Address) -> Result<Address, RegistryError> {
    sdp_intents_engine::find_program_address(seeds, program).ok_or(RegistryError::NoAddress)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_constant_is_the_registry() {
        assert_eq!(bs58::encode(REGISTRY_PROGRAM.0).into_string(), "RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky");
    }

    #[test]
    fn the_end_discriminator_is_anchors() {
        let digest: [u8; 32] = Sha256::digest(b"global:end_intent").into();

        assert_eq!(digest[..8], sdp_intents_spec::END_INTENT);
    }

    #[test]
    fn the_constant_is_the_upgradeable_loader() {
        assert_eq!(bs58::encode(UPGRADEABLE_LOADER.0).into_string(), "BPFLoaderUpgradeab1e11111111111111111111111");
    }
}
