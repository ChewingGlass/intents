//! The Solana off-chain message that a wallet may wrap around an owner's text. `offchain` gives the
//! format.
//!
//! An item that no program calls builds only off chain, under `cfg(not(target_os = "solana"))`.
//! A program that calls one does not compile.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

pub mod offchain;
