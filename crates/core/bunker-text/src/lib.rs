//! The text that an owner signs, beyond the intent's part that the registry renders: the scope
//! rules, the message age and the relay fee. The programs and each client build the same text from
//! these functions.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

#[cfg(not(target_os = "solana"))]
mod execution;
pub mod offchain;
mod policy;
mod scope;

#[cfg(not(target_os = "solana"))]
pub use execution::has_execution_commitment;
#[cfg(not(target_os = "solana"))]
pub use policy::CLOCK_SKEW_SECONDS;
pub use policy::{MessageAge, MessageWindow, LONGEST_MAXIMUM_SECONDS, SHORTEST_MAXIMUM_SECONDS};
pub use scope::{
    candidate_keys, implementation_key, interface_key, organization_key, wrapper_key, ExactVersion, ScopeError,
    ScopeKind, ScopeRule,
};

use alloc::format;
use alloc::string::{String, ToString};
use core::num::NonZeroU64;

use intents_render::{base58, with_decimals};
use intents_spec::Address;

/// An optional, exact payment from the wallet to a relay. The system-program address names SOL;
/// every other asset is a token mint, and `amount` is always in base units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayFee {
    pub mint: Address,
    pub amount: NonZeroU64,
    pub recipient: Address,
}

impl RelayFee {
    /// The payment is outside the registry's intent, but inside the owner's signature. Token
    /// amounts deliberately use base units and the full mint, so a relay cannot supply a false
    /// symbol or scale.
    pub fn line(&self) -> String {
        let amount = if self.mint == Address([0; 32]) {
            format!("{} SOL", with_decimals(self.amount.to_string(), Some(9)))
        } else {
            format!("{} base units of token {}", self.amount, base58(&self.mint))
        };

        format!("Relay: {amount} to {}", base58(&self.recipient))
    }
}
