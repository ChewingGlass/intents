//! Solana messages of each version: legacy, v0, and v1. A message decodes to the planner's
//! [`sdp_intents_planner::Transaction`], and a transaction compiles to a message of any version.
//!
//! A v0 message names some accounts through lookup tables. [`WireMessage::lookup_tables`] gives the
//! tables, and the caller fetches them, so decoding does no IO. A legacy or v0 message sets its
//! budget with ComputeBudget instructions. Those instructions stay in the decoded transaction, so
//! each position is the one that the instructions sysvar gives onchain.
//!
//! The crate makes no RPC calls, so it also builds for WebAssembly. Without its `solana` feature it
//! holds only [`ResolvedKeys`], which needs neither `std` nor a Solana crate, so a program uses it.

#![cfg_attr(not(feature = "solana"), no_std)]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

mod keys;

pub use keys::{MessageKey, MissingTableKey, ResolvedKeys, TableLookup};

#[cfg(feature = "solana")]
mod budget;
#[cfg(feature = "solana")]
mod convert;
#[cfg(feature = "solana")]
mod error;
#[cfg(feature = "solana")]
mod landed;
#[cfg(feature = "solana")]
mod lookup;
#[cfg(all(test, feature = "solana"))]
mod tests;
#[cfg(feature = "solana")]
mod transaction;
#[cfg(feature = "solana")]
mod wire;

#[cfg(feature = "solana")]
pub use convert::{planner_instruction, solana_address, solana_instruction, v1_message};
#[cfg(feature = "solana")]
pub use error::MessageError;
#[cfg(feature = "solana")]
pub use landed::LandedKeys;
#[cfg(feature = "solana")]
pub use lookup::LookupTable;
#[cfg(feature = "solana")]
pub use transaction::{read_transaction, SignedMessage};
#[cfg(feature = "solana")]
pub use wire::{MessageVersion, WireMessage};
