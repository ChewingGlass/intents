//! The accounts of the registry program and of the programs that read them: the seeds and names of
//! the registry, a wallet's scope, the guard hook ABI, the scratch account, labels, and the Vector
//! identity and flow.

pub mod guard_hook;
pub mod labels;
pub mod scope;
pub mod scope_rule;
pub mod scratch;
mod seeds;
pub mod vector_flow;
pub mod vector_identity;

pub use seeds::{
    is_id_part, version_seeds, BUFFER_SEED, CIRCUIT_SEED, CONFIG_SEED, END_INTENT, EXECUTE, IMPLEMENTATION_SEED,
    INDEX_SEED, INTERFACE_SEED, ORGANIZATION_SEED, REGISTRY_PROGRAM, VERSION_HEADER_LEN,
};
