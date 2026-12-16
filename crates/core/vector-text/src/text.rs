//! The text that the owner signs: the registry's part, then the lines that the verifier adds.

use alloc::string::String;

use intents_spec::cluster::Cluster;
pub use intents_vector_message::{vector_cancel_message, vector_message_suffix, vector_relay_message};
use solana_program_error::ProgramError;

use crate::operation::Relay;

/// The whole text of an intent: the rendered part, the `Relay:` lines of a paid text, and the suffix.
pub enum SignedText<'a> {
    Unpaid { part: &'a [u8], suffix: String },
    Relayed(String),
}

impl<'a> SignedText<'a> {
    pub fn new(
        part: &'a [u8],
        relay: Option<&Relay>,
        cluster: Cluster,
        effective_nonce: &[u8; 32],
    ) -> Result<Self, ProgramError> {
        let Some(relay) = relay else {
            return Ok(Self::Unpaid { part, suffix: vector_message_suffix(cluster, effective_nonce) });
        };

        let intent = core::str::from_utf8(part).map_err(|_| ProgramError::InvalidInstructionData)?;
        let text = vector_relay_message(intent, cluster, effective_nonce, relay.amount, relay.recipient)
            .ok_or(ProgramError::InvalidInstructionData)?;

        Ok(Self::Relayed(text))
    }

    /// The text in the pieces that a scheme hashes in order. A relayed text is one piece.
    pub fn parts(&self) -> [&[u8]; 2] {
        match self {
            Self::Unpaid { part, suffix } => [part, suffix.as_bytes()],
            Self::Relayed(text) => [text.as_bytes(), &[]],
        }
    }
}
