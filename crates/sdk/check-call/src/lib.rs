//! A plan as a Vector text transaction, and the fee that a relayer of one receives. It does no IO, so
//! the client and the programs' tests both build transactions with it.

#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

#[cfg(any(test, feature = "test-support"))]
pub mod relay_fixture;
pub mod relay_payer;
pub mod vector;

fn text(cause: impl std::fmt::Display) -> String {
    cause.to_string()
}

mod stated_signers;
pub use stated_signers::set_stated_signers;
