//! Text authorization for Blueshift's Vector program: the parsing and the text that the verifiers
//! `text-ed25519` and `text-mldsa44` share. A verifier reads its accounts, calls the registry and
//! checks the owner's signature. This crate reads the bytes that the verifier gives it: the
//! instruction data, the instructions sysvar, the Vector accounts and the registry documents.
//! It holds no account and calls no program.
#![no_std]

extern crate alloc;

pub mod accounts;
pub mod args;
pub mod cancel;
pub mod compact;
mod error;
pub mod flow;
pub mod operation;
pub mod passthrough;
mod relay;
pub mod shape;
pub mod signature;
mod span;
pub mod text;
pub mod transaction;
pub mod vector;
pub mod wallet;

use solana_address::Address;

pub use error::VectorTextError;
pub use intents_bunker_text::RelayFee;
pub use intents_spec::cluster::Cluster;
pub use relay::SYSTEM_TRANSFER;
pub use text::{vector_cancel_message, vector_message_suffix, vector_relay_message};

pub const REGISTRY: Address = Address::new_from_array(intents_spec::REGISTRY_PROGRAM.0);
pub const VECTOR_ID: Address = Address::new_from_array(Cluster::Mainnet.vector().0);

/// The verifier that runs, and the Vector program and the cluster that its build serves.
pub struct Deployment<'a> {
    pub verifier: &'a Address,
    pub vector: &'a Address,
    pub cluster: Cluster,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localnet_uses_the_mainnet_vector_address() {
        assert_eq!(Cluster::Localnet.vector(), Cluster::Mainnet.vector());
    }

    #[test]
    fn the_network_text_names_each_cluster() {
        for cluster in [Cluster::Localnet, Cluster::Devnet, Cluster::Mainnet] {
            assert_eq!(cluster.network(), intents_render::network_name(cluster.name()));
        }
    }
}
