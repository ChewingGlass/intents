//! The text of an intent that a signer reads: each value that a template names, the template
//! rendered with them, and the intent's part of a message. The planner, the verifier, and the
//! programs that check a signed message all render with this crate, so each produces the same bytes.
//!
//! The crate allocates, and has no IO, so it builds for a program.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.
//!
//! The programs build without link-time optimization. A program can inline a function of this
//! crate only when the function is `#[inline]`, so the functions that the programs call most have
//! the attribute.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

mod bundle;
mod chained;
mod error;
#[cfg(not(target_os = "solana"))]
mod guarantee;
mod intent;
mod names;
mod nested;
#[cfg(not(target_os = "solana"))]
pub mod parse;
mod printed;
#[cfg(kani)]
mod proofs;
mod template;
mod values;

pub use bundle::{bundle_text, relay_line, BundleText, RelayLine, RentLine, StepText};
pub use chained::ChainedText;
pub use error::RenderError;
#[cfg(not(target_os = "solana"))]
pub use guarantee::REMOTE_BUILD;
#[cfg(not(target_os = "solana"))]
pub use intent::PayerNames;
pub use intent::{network_name, printable, rent_line, sol, MessagePart};
pub use intents_spec::time::utc_time;
pub use names::{Name, Names, OwnAccounts};
#[cfg(not(target_os = "solana"))]
pub use nested::{nested_intent_display, unchecked_message_text};
pub use nested::{nested_intent_text, NestedIntent};
pub use template::{base58, decimal_digits, hex_bytes, hex_text, printed_text, quoted, with_decimals, Column};
pub use values::{intent_outputs, OutputValues, Reader, Typed, Value, Values, UNMEASURED_OUTPUT};
