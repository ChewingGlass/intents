//! A plan as the call of a program that runs its intent by CPI, and the intents that landed calls
//! hold. It does no IO, so the client and the programs' tests both build calls with it.

#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

pub mod bunker;
pub mod check_call;
pub mod landed;
pub mod relay_payer;

fn text(cause: impl std::fmt::Display) -> String {
    cause.to_string()
}

mod stated_signers;
pub use stated_signers::set_stated_signers;
