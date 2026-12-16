//! The text of an intent that a signer reads: each value that a template names, the template
//! rendered with them, and the intent's part of a message. The planner, the verifier, and the
//! programs that check a signed message all render with this crate, so each produces the same bytes.
//!
//! The crate allocates, and has no IO, so it builds for a program.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

mod error;
mod flow;
#[cfg(not(target_os = "solana"))]
mod guarantee;
mod intent;
mod names;
#[cfg(not(target_os = "solana"))]
pub mod parse;
mod printed;
#[cfg(kani)]
mod proofs;
mod stated;
mod template;
mod time;
mod values;

pub use error::RenderError;
pub use flow::AtomicFlowText;
#[cfg(not(target_os = "solana"))]
pub use guarantee::REMOTE_BUILD;
#[cfg(not(target_os = "solana"))]
pub use intent::{checks_text, flow_steps_text, PayerNames};
pub use intent::{flow_text, network_name, printable, rent_line, sol, MessagePart, NestedChecks, Publisher};
pub use names::{Name, NameSource};
#[cfg(not(target_os = "solana"))]
pub use stated::stated_intent_display;
pub use stated::{
    stated_flow_message, stated_flow_message_in, stated_intent_message, stated_intent_message_in, stated_step_intent,
    StatedIntent,
};
pub use template::{base58, printed_text, quoted, with_decimals, Column};
pub use time::utc_time;
pub use values::{intent_outputs, Reader, Table, Typed, Value, Values, UNBOUND};
