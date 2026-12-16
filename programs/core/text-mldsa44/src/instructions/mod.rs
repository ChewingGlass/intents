//! The signature buffer, which only ML-DSA-44 needs. `crate::verifier::instructions` holds the
//! instructions that both verifiers share.

mod close_signature_buffer;
mod open_signature_buffer;
mod write_signature_buffer;

pub use close_signature_buffer::*;
pub use open_signature_buffer::*;
pub use write_signature_buffer::*;
