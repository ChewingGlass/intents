//! The signature schemes of an owner. Each scheme is one module, and only that module reads the bytes
//! of its keys and signatures.

#![no_std]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

extern crate alloc;

pub mod ed25519;
pub mod ml_dsa_44;
pub mod offchain;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemeError {
    /// The bytes are not a signature of the scheme, or they do not sign the message for the key.
    WrongSignature,
    /// The bytes are not a key of the scheme.
    WrongKey,
}
