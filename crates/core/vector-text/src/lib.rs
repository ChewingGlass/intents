//! Text authorization for Blueshift's Vector program: the parsing and the text that the verifiers
//! `text-ed25519` and `text-mldsa44` share. A verifier reads its accounts, calls the registry and
//! checks the owner's signature. This crate reads the bytes that the verifier gives it: the
//! instruction data, the instructions sysvar and the Vector accounts. It holds no account and calls
//! no program.
//!
//! The registry renders and checks the part of the text that names the calls. This crate writes
//! the lines after it: the network and the nonce, and the cancel text.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

pub mod args;
pub mod calls;
mod error;
#[cfg(not(target_os = "solana"))]
mod execution;
pub mod passthrough;
pub mod shape;
pub mod signature;
pub mod text;
pub mod transaction;
pub mod vector;
pub mod wallet;

use solana_address::Address;

pub use error::VectorTextError;
#[cfg(not(target_os = "solana"))]
pub use execution::has_execution_commitment;
pub use intents_spec::chain::cluster::Cluster;
#[cfg(not(target_os = "solana"))]
pub use intents_spec::CLOCK_SKEW_SECONDS;
pub use intents_spec::{MessageAge, MessageWindow, LONGEST_MAXIMUM_SECONDS, SHORTEST_MAXIMUM_SECONDS};
#[cfg(not(target_os = "solana"))]
pub use text::RelayFee;
pub use text::{vector_cancel_message, vector_message_suffix};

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
