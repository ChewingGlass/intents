//! The handlers, accounts and state that `text-ed25519` and `text-mldsa44` share. Each handler is
//! generic over a `VerifierProgram`, which gives the program's address, cluster and scheme.
//!
//! Anchor ties the owner of an `#[account]` type to `crate::ID`, and an accounts struct cannot be
//! generic. So `program!` stamps into the program the pause, the signature buffer of a scheme that
//! takes one, and each accounts struct that holds them or names the cluster's Vector program.

use anchor_lang::prelude::*;
use intents_owner_schemes::SignatureLocation;
use intents_vector_text::{Cluster, Deployment};

extern crate alloc;

pub mod account;
mod cancel;
pub mod error;
pub mod instructions;
mod intent;
mod owner;
mod program;
mod registry;
pub mod signature_buffer;
pub mod state;

pub use owner::verify_owner;

/// The program of a verifier. `program!` implements it for the program's `Verifier`.
pub trait VerifierProgram: Sized {
    type Scheme: SignatureScheme;
    type RegistryAccounts: TryAccounts;

    const ID: Address;
    const CLUSTER: Cluster;
    const VECTOR_PROGRAM: Address = Address::new_from_array(Self::CLUSTER.vector().0);
    const DEPLOYMENT: Deployment<'static> =
        Deployment { verifier: &Self::ID, vector: &Self::VECTOR_PROGRAM, cluster: Self::CLUSTER };
}

/// The signature scheme of a verifier's owners. [`verify_owner`] reads the key from the Vector
/// identity and builds the signed message from the envelope and the text.
pub trait SignatureScheme {
    const KEY_LEN: usize;
    const SIGNATURE: SignatureLocation;

    type PublicKey: ?Sized;

    /// The public key from the owner's `key` and what `Expand` added after the scope tail.
    fn public_key<'a>(key: &'a [u8], added: &'a [u8]) -> Result<&'a Self::PublicKey>;

    /// The key that a Solana off-chain message around the text must name as a signer. `None` means
    /// that the owner signs only the text itself.
    fn envelope_signer(_key: &Self::PublicKey) -> Option<&[u8; 32]> {
        None
    }

    /// Refuses a signature that `key` did not make over `message`, which is in pieces.
    fn verify(key: &Self::PublicKey, message: &[&[u8]], signature: &[u8]) -> Result<()>;

    /// Vector's `Expand`: returns the next piece of the identity after `added`, or nothing. By default
    /// `Expand` adds nothing, and accepts only a complete identity.
    fn expand(key: &[u8], added: &[u8]) -> Result<()> {
        Self::public_key(key, added).map(|_| ())
    }
}

#[doc(hidden)]
pub mod __private {
    pub use intents_accounts::loader::LOADER;
    pub use intents_owner_schemes::SignatureLocation;
    pub use intents_vector_text::Cluster;
}
