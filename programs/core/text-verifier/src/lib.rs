//! The handlers, accounts and state that `text-ed25519` and `text-mldsa44` share. Each handler is
//! generic over a `VerifierProgram`, which gives the program's address, cluster and scheme.
//!
//! Anchor ties the owner of an `#[account]` type to `crate::ID`, and an accounts struct cannot be
//! generic. So `program!` stamps into the program the pause, and each accounts struct that holds
//! the pause or names the cluster's Vector program.

use anchor_lang::prelude::*;
use intents_vector_text::signature::SignatureLocation;
use intents_vector_text::{Cluster, Deployment};

use crate::account::NonceOrVector;

extern crate alloc;

pub mod account;
mod cancel;
pub mod error;
pub mod instructions;
mod intent;
mod owner;
mod program;
mod registry;
pub mod state;

pub use owner::verify_owner;

/// The program of a verifier. `program!` implements it for the program's `Verifier`.
pub trait VerifierProgram: Sized {
    type Scheme: SignatureScheme;
    type RegistryAccounts: TryAccounts;
    type NonceAccounts: TryAccounts + AsRef<NonceOrVector<Self>>;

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
    const ENVELOPES: Envelopes;

    type PublicKey: ?Sized;

    /// The key of the identity `identity || scope || index || added`.
    fn public_key<'a>(identity: &'a [u8], added: &'a [u8]) -> Result<&'a Self::PublicKey>;

    /// Refuses a signature that `key` did not make over `message`, which is in pieces.
    fn verify(key: &Self::PublicKey, message: &[&[u8]], signature: &[u8]) -> Result<()>;

    /// Vector's `Expand`: returns the next piece of the identity after `added`, or nothing. By default
    /// `Expand` adds nothing, and accepts only a complete identity.
    fn expand(identity: &[u8], added: &[u8]) -> Result<()> {
        Self::public_key(identity, added).map(|_| ())
    }
}

/// What an owner may sign around the text.
pub enum Envelopes {
    TextOnly,
    /// The text, or a Solana off-chain message that names the 32-byte identity key as a signer.
    OffchainMessage,
}

#[doc(hidden)]
pub mod __private {
    pub use intents_accounts::loader::LOADER;
    pub use intents_vector_text::signature::{CANCEL_BUFFER_SLOT, INTENT_BUFFER_SLOT};
    pub use intents_vector_text::Cluster;
}
