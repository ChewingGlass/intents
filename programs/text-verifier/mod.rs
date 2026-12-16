//! The handlers, accounts and state that `text-ed25519` and `text-mldsa44` share. Each program
//! mounts this directory as `crate::verifier` with `#[path]`, so `crate::ID`, the pause account and
//! every PDA belong to that program. A shared crate cannot hold them: Anchor ties an `#[account]`
//! type and each `seeds` constraint to `crate::ID`.
//!
//! The program supplies `crate::Scheme`, its `SignatureScheme`, and its own `#[program]` with one
//! line for each handler.

use anchor_lang::prelude::*;
use intents_vector_text::signature::SignatureLocation;
use intents_vector_text::{Cluster, Deployment};

mod cancel;
pub mod entrypoint;
pub mod error;
mod flow;
pub mod instructions;
mod intent;
mod owner;
mod scope;
mod span;
pub mod state;

/// The signature scheme of a verifier's owners.
pub trait SignatureScheme {
    const KEY_LEN: usize;
    const SIGNATURE: SignatureLocation;

    /// Vector's `Expand`: returns the next piece of the identity after `added`, or nothing.
    fn expand(key: &[u8], added: &[u8]) -> Result<()>;

    /// Refuses a signature that the key did not make over `parts`.
    fn verify(key: &[u8], added: &[u8], envelope: &[u8], parts: &[&[u8]], signature: &[u8]) -> Result<()>;
}

#[cfg(all(feature = "devnet", feature = "mainnet"))]
compile_error!("Select one cluster: `devnet` or `mainnet`.");
#[cfg(feature = "devnet")]
pub const CLUSTER: Cluster = Cluster::Devnet;
#[cfg(feature = "mainnet")]
pub const CLUSTER: Cluster = Cluster::Mainnet;
// A build without a cluster feature signs `Network: localnet`. A deployed program must not use it.
#[cfg(not(any(feature = "devnet", feature = "mainnet")))]
pub const CLUSTER: Cluster = Cluster::Localnet;

pub const VECTOR_PROGRAM: Address = Address::new_from_array(CLUSTER.vector().0);

pub fn deployment() -> Deployment<'static> {
    Deployment { verifier: &crate::ID, vector: &VECTOR_PROGRAM, cluster: CLUSTER }
}
