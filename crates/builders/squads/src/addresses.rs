use intents_spec::Address;
use squads_builder_layout::program::{
    FIRST_VAULT, SEED_EPHEMERAL_SIGNER, SEED_MULTISIG, SEED_PREFIX, SEED_PROGRAM_CONFIG, SEED_PROPOSAL,
    SEED_TRANSACTION, SEED_VAULT,
};

use crate::SQUADS_PROGRAM;

pub fn vault_address(multisig: &Address) -> Result<Address, String> {
    find(&[SEED_PREFIX, &multisig.0, SEED_VAULT, &FIRST_VAULT])
}

pub fn multisig_address(create_key: &Address) -> Result<Address, String> {
    find(&[SEED_PREFIX, SEED_MULTISIG, &create_key.0])
}

pub fn program_config_address() -> Result<Address, String> {
    find(&[SEED_PREFIX, SEED_PROGRAM_CONFIG])
}

pub fn transaction_address(multisig: &Address, index: u64) -> Result<Address, String> {
    find(&[SEED_PREFIX, &multisig.0, SEED_TRANSACTION, &index.to_le_bytes()])
}

pub fn proposal_address(multisig: &Address, index: u64) -> Result<Address, String> {
    find(&[SEED_PREFIX, &multisig.0, SEED_TRANSACTION, &index.to_le_bytes(), SEED_PROPOSAL])
}

/// The ephemeral signer at `index` of the transaction at `transaction`. Squads signs for it only
/// while it executes that transaction.
pub fn ephemeral_signer_address(transaction: &Address, index: u8) -> Result<Address, String> {
    find(&[SEED_PREFIX, &transaction.0, SEED_EPHEMERAL_SIGNER, &[index]])
}

fn find(seeds: &[&[u8]]) -> Result<Address, String> {
    intents_registry_client::find_program_address(seeds, &SQUADS_PROGRAM).map_err(|error| error.to_string())
}
