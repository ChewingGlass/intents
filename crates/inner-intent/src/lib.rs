//! An intent that a program runs as its PDA (`DESIGN.md`, 4.7). The registry's `begin_inner_intent`
//! proves that the instructions are what the implementation builds for the intent, and writes the
//! guards of its postconditions and the intent's part of the text to the intent scratch account. A
//! program that acts for a signed text verifies the signature over that text itself. The program then
//! runs the instructions in order, and signs only for its PDA. Last, `end_intent` evaluates the
//! guards and closes the scratch account. The bunker and SDP's ring program both run intents so.
//!
//! The accounts are the check's, in its order: eight fixed accounts, which end with the scratch
//! account and the System program, then the accounts that the instructions name by index, then any
//! account that only the registry reads. The check's data is the registry instruction's data as it
//! is, without the output policy, which the program adds.
//!
//! A program gets an [`InnerIntent`] only from [`InnerIntent::as_pda`], which applies the payer
//! rule and the program's [`SignedTextPolicy`]. It runs the instructions only from a
//! [`BegunIntent`], which only [`InnerIntent::begin`] returns. [`BegunIntent::steps`] hands back to
//! the program each call of itself that it allows ([`Steps`]). A key other than the PDA signs the
//! span only when it names a [`FreshAccount`], so a relayer's signature never reaches it. A rent
//! payer funds an account only by signing, so only the PDA or a new account pays the span's rent.

#![no_std]

extern crate alloc;

mod check_data;
mod error;
mod fresh;
mod intent;
mod recent;
mod signer;
mod steps;

use pinocchio::Address;

pub use error::InnerError;
pub use fresh::FreshAccount;
pub use intent::{BegunIntent, InnerIntent, OutputPolicy, PdaRentAllowance};
pub use recent::{slot_hash, SLOT_HASHES};
pub use signer::{Pda, PdaSigner, RentPolicy, SignedTextPolicy};
pub use steps::{IntentEnded, OwnCall, OwnCallAccount, Step, Steps};

pub const REGISTRY: Address = Address::new_from_array(sdp_intents_spec::REGISTRY_PROGRAM.0);

/// The first 8 bytes of the SHA-256 of `name`, as Anchor names an instruction.
pub fn discriminator(name: &[u8]) -> [u8; 8] {
    let digest = solana_sha256_hasher::hash(name).to_bytes();
    let [discriminator, ..] = digest.as_chunks::<8>().0 else { return [0; 8] };

    *discriminator
}
