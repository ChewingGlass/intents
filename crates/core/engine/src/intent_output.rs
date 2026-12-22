//! The value of an intent output (`DESIGN.md`, 4.7.1): what a stored transaction calls. A vote's
//! builder computes it from the stored transaction, and the registry computes it from the nested
//! call that the text renders. So the text matches only the call that the transaction holds.
//!
//! allow-verbose: a vote's builder, the registry and the planner each build these bytes. Each kind
//! starts with its own tag byte, so values of two kinds never share a preimage:
//!
//! - one `registry.execute`: `SHA-256(1 ‖ instruction data)`;
//! - any other message, which nothing checks: `SHA-256(0 ‖ message)`.

use solana_sha256_hasher::hashv;

const UNCHECKED: u8 = 0;
const EXECUTE: u8 = 1;

/// What a stored transaction calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoredCall<'a> {
    /// One `registry.execute`, with this instruction data.
    Execute(&'a [u8]),
    /// The bytes of a message of another form, such as a transaction from the Squads app.
    Unchecked(&'a [u8]),
}

impl StoredCall<'_> {
    /// The intent output of a vote on this call.
    pub fn output(&self) -> [u8; 32] {
        let (tag, bytes) = match self {
            Self::Execute(data) => (EXECUTE, data),
            Self::Unchecked(message) => (UNCHECKED, message),
        };

        hashv(&[&[tag], bytes]).to_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_and_each_call_gives_another_output() {
        let outputs = [
            StoredCall::Unchecked(&[1, 2]),
            StoredCall::Unchecked(&[1, 3]),
            StoredCall::Execute(&[1, 2]),
            StoredCall::Execute(&[1, 3]),
        ]
        .map(|call| call.output());

        for (at, output) in outputs.iter().enumerate() {
            assert!(outputs.iter().skip(at + 1).all(|other| other != output));
        }
    }
}
