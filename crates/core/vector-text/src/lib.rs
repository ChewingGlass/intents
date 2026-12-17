//! Text authorization for Blueshift's Vector program: the parsing and the text that the verifiers
//! `text-ed25519` and `text-mldsa44` share. A verifier reads its accounts, calls the registry and
//! checks the owner's signature. This crate reads the bytes that the verifier gives it: the
//! instruction data, the instructions sysvar, the Vector accounts and the registry documents.
//! It holds no account and calls no program.
//!
//! The registry and each client build the same text from `text` and the spec's message window and
//! scope rules: the lines after the intent's part, the validity window and the scope rules.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

pub mod accounts;
pub mod args;
pub mod cancel;
pub mod compact;
mod error;
#[cfg(not(target_os = "solana"))]
mod execution;
pub mod flow;
pub mod operation;
pub mod passthrough;
mod relay;
mod scope_key;
pub mod shape;
pub mod signature;
mod span;
pub mod text;
pub mod transaction;
pub mod vector;
pub mod wallet;

use solana_address::Address;

pub use error::VectorTextError;
#[cfg(not(target_os = "solana"))]
pub use execution::has_execution_commitment;
pub use intents_spec::chain::cluster::Cluster;
pub use intents_spec::registry::scope_rule::{ExactVersion, ScopeError, ScopeKind, ScopeRule};
#[cfg(not(target_os = "solana"))]
pub use intents_spec::CLOCK_SKEW_SECONDS;
pub use intents_spec::{MessageAge, MessageWindow, LONGEST_MAXIMUM_SECONDS, SHORTEST_MAXIMUM_SECONDS};
pub use relay::SYSTEM_TRANSFER;
pub use scope_key::{candidate_keys, implementation_key, interface_key, organization_key, wrapper_key};
pub use text::{vector_cancel_message, vector_message_suffix, vector_relay_message, vector_rent_block, RelayFee};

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
