//! The handlers, accounts and state that `text-ed25519` and `text-mldsa44` share. Each handler is
//! generic over a `VerifierProgram`, which gives the program's address, cluster and scheme.
//!
//! Anchor ties the owner of an `#[account]` type to `crate::ID`, and an accounts struct cannot be
//! generic. So `program!` stamps into the program the pause, and each accounts struct that holds
//! the pause or names the cluster's Vector program.

use anchor_lang::prelude::*;
use intents_vector_text::args::Envelope;
use intents_vector_text::signature::SignatureLocation;
use intents_vector_text::{Cluster, Deployment};

extern crate alloc;

mod cancel;
pub mod error;
mod flow;
pub mod instructions;
mod intent;
mod owner;
mod program;
mod scope;
mod span;
pub mod state;

/// The program of a verifier. `program!` implements it for the program's `Verifier`.
pub trait VerifierProgram {
    type Scheme: SignatureScheme;

    const ID: Address;
    const CLUSTER: Cluster;
    const VECTOR_PROGRAM: Address = Address::new_from_array(Self::CLUSTER.vector().0);
    const DEPLOYMENT: Deployment<'static> =
        Deployment { verifier: &Self::ID, vector: &Self::VECTOR_PROGRAM, cluster: Self::CLUSTER };

    /// Refuses the first of `accounts` unless it is the program's pause, and the pause is clear.
    fn require_running(accounts: &[AccountView]) -> Result<()>;
}

/// The signature scheme of a verifier's owners.
pub trait SignatureScheme {
    const KEY_LEN: usize;
    const SIGNATURE: SignatureLocation;

    /// Vector's `Expand`: returns the next piece of the identity after `added`, or nothing.
    fn expand(key: &[u8], added: &[u8]) -> Result<()>;

    /// Refuses a signature that the key did not make over `parts`.
    fn verify(key: &[u8], added: &[u8], envelope: Envelope<'_>, parts: &[&[u8]], signature: &[u8]) -> Result<()>;
}

/// The program id of the accounts structs of this crate. Anchor reads it only for a PDA or an
/// optional account, and these structs hold neither.
pub const NO_PROGRAM: Address = Address::new_from_array([0; 32]);

#[doc(hidden)]
pub mod __private {
    pub use intents_vector_text::transaction::INSTRUCTIONS_SYSVAR;
    pub use intents_vector_text::{Cluster, REGISTRY};
}
