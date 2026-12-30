//! The planner's verifier as a WebAssembly module, which `@intents/verifier` loads. A signer
//! runs it in its own process against its own RPC, so the service that planned a transaction does
//! not also verify it.
//!
//! The module does no IO. Each [`step`] takes a message and every account that the caller fetched
//! so far. It returns the accounts to fetch next, or what the message proves. The lookup tables
//! come first, because the message decodes only with them.
//!
//! allow-verbose: the input layout is a wire format that `@intents/verifier` builds bytes from.
//! The input is little-endian:
//!
//! ```text
//! u32 message_len, message
//! u32 account_count, then for each account:
//!   u8 address_len, address as base58
//!   u8 exists, and when it is 1:
//!     u8 owner_len, owner as base58, u64 lamports, u32 data_len, data
//! then, when the caller knows any intent or names a reviewer, u32 intent_count, then for each intent:
//!   u32 intent_len, the whole intent document
//! then, when the caller names a reviewer, u32 reviewer_count, then for each account of the reviewer:
//!   u8 address_len, address as base58
//! ```
//!
//! The reviewer is the account that the signer signs as. The text prints the own labels of the
//! principal only when the reviewer holds it, as the planner renders it for the request's reviewer.
//!
//! A private intent goes onchain with its private inputs blanked, so its message renders from the
//! known intent that blanks to it.
//!
//! The output is JSON: `{ "fetch": [address] }`, `{ "verified": { message, intents, unverified } }`,
//! or `{ "error": { code, message } }`.

mod abi;
mod address;
mod amounts;
mod guard_steps;
mod input;
mod landed;
mod registry_interface;
mod registry_review;
mod relay;
mod request_documents;
mod review;
mod signing_review;
mod stated_action;
#[cfg(test)]
mod tests;
mod vector_review;
mod vector_signed_message;
mod vector_transaction;
mod vector_wallet;
mod verification;

pub use abi::{
    guard_steps, input, intent_amounts, interface_key, landed, output, registry_interface, signing_review,
    stated_action, vector_relay, vector_signed_message, vector_wallet, verify,
};
pub use input::{Input, InputError};
pub use verification::{step, Step, StepError};
