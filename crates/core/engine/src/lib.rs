//! Turns an intent and its implementations into instructions. The service and the registry program run the
//! same code.
//!
//! The engine reads the views of `intents-spec`. It never fetches an account, and it allocates
//! nothing. The caller holds the accounts behind [`Chain`]:
//!
//! 1. [`Recipe::parse`] checks that the intent fits the interface and the implementation.
//! 2. [`Recipe::resolve`] derives each account address and checks the owner hints. It returns
//!    [`Resolution::Missing`] with every account whose data the next step needs. The service fetches
//!    those in one call and resolves again, once for each `read` address level.
//! 3. [`Recipe::instructions`] yields the instructions of a static recipe. [`Recipe::builder_call`]
//!    gives the call of a program recipe, with the accounts that the builder asked for in earlier
//!    rounds. The data borrows from the documents and the chain.
//!
//! ```
//! use intents_engine::{Chain, EngineError, Payers, Recipe, Resolution};
//! use intents_spec::Address;
//!
//! /// The service's account cache. `fetch` loads accounts with one `getMultipleAccounts`.
//! trait Cache: Chain {
//!     fn fetch<'a>(&mut self, addresses: impl Iterator<Item = &'a Address>);
//! }
//!
//! fn build(documents: [&[u8]; 3], payers: Payers<'_>, cache: &mut impl Cache) -> Result<(), EngineError> {
//!     let [interface, implementation, intent] = documents;
//!     let mut recipe = Recipe::parse(interface, implementation, intent, payers)?;
//!
//!     while let Resolution::Missing(missing) = recipe.resolve(&*cache)? {
//!         cache.fetch(missing.addresses());
//!     }
//!
//!     for instruction in recipe.instructions(&*cache)? {
//!         let instruction = instruction?;
//!         // instruction.program, instruction.accounts(), and instruction.data()
//!     }
//!
//!     Ok(())
//! }
//! ```
//!
//! A program backs [`Chain`] with the accounts of its instruction, so one `resolve` completes or
//! fails. It then compares each resolved address with the account at that place, and each built
//! instruction with the instructions sysvar.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.
//!
//! The programs build without link-time optimization. A program can inline a function of this
//! crate only when the function is `#[inline]`, so the functions that the programs call most have
//! the attribute.

#![cfg_attr(not(test), no_std)]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

#[cfg(test)]
extern crate alloc;

mod borsh;
mod chain;
mod chained;
#[cfg(not(target_os = "solana"))]
mod compute;
mod conditions;
mod documents;
mod error;
mod field;
mod hints;
mod instructions;
mod intent_output;
mod kinds;
#[cfg(not(target_os = "solana"))]
mod measured;
mod message_instruction;
pub mod payers;
mod pda;
mod private;
mod recipe;
#[cfg(not(target_os = "solana"))]
mod rent;
mod resolve;
mod stated;
pub mod token;
mod value;

#[cfg(test)]
mod test_support;

pub use borsh::{output_len, value_len, BorshReader, Scalar};
pub use chain::{AccountData, Chain, NoAccounts};
pub use chained::{MeasuredBy, MeasuredField, MeasuredSource};
#[cfg(not(target_os = "solana"))]
pub use compute::Computed;
pub use conditions::{Condition, PresentSigner, SignerKind};
pub use documents::Checked;
pub use error::EngineError;
pub use field::AccountField;
pub use instructions::{BuiltAccount, BuiltInstruction, Instructions, TableAccount};
pub use intent_output::StoredCall;
pub use kinds::{DeclaredAuthority, DeclaredKind};
#[cfg(not(target_os = "solana"))]
pub use measured::{Absence, Landing, MeasuredValue, TokenBalance};
pub use message_instruction::MessageInstruction;
pub use payers::Payers;
pub use pda::{
    associated_token_account, create_program_address, find_program_address, find_program_address_and_bump,
    program_address, ProgramAddress, ASSOCIATED_TOKEN_PROGRAM,
};
#[cfg(not(target_os = "solana"))]
pub use private::blank_private_inputs;
pub use recipe::{Missing, NamedAta, Recipe, Resolution};
#[cfg(not(target_os = "solana"))]
pub use rent::{rent_exempt_minimum, Rent, RENT_SYSVAR};
pub use stated::{index_address, version_address};
pub use value::Bytes;
