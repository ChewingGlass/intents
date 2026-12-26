//! The value of an intent output (`DESIGN.md`, 4.7.1): what a stored transaction calls. A vote's
//! builder computes it from the stored transaction, and the registry computes it from the nested
//! call that the text renders. So the text matches only the call that the transaction holds.
//!
//! allow-verbose: a vote's builder, the registry and the planner each build these bytes. Each kind
//! starts with its own tag byte, so values of two kinds never share a preimage:
//!
//! - one `registry.execute`: `SHA-256(2 ‖ instruction data ‖ interface version ‖ implementation
//!   version)`. The data does not name the step's documents, so the addresses of its two version
//!   accounts follow it;
//! - any other message, which nothing checks: `SHA-256(0 ‖ message)`.
//!
//! Tag 1 was an `execute` whose intent named its documents. No value takes it again.

use intents_spec::IntentVersions;
use solana_sha256_hasher::hashv;

const UNCHECKED: u8 = 0;
const EXECUTE: u8 = 2;

/// What a stored transaction calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoredCall<'a> {
    /// One `registry.execute`, with this instruction data, whose step names these version accounts.
    Execute { data: &'a [u8], versions: &'a IntentVersions },
    /// The bytes of a message of another form, such as a transaction from the Squads app.
    Unchecked(&'a [u8]),
}

impl StoredCall<'_> {
    /// The intent output of a vote on this call.
    pub fn output(&self) -> [u8; 32] {
        match self {
            Self::Execute { data, versions } => hashv(&[&[EXECUTE], data, bytemuck::bytes_of(*versions)]),
            Self::Unchecked(message) => hashv(&[&[UNCHECKED], message]),
        }
        .to_bytes()
    }
}

#[cfg(test)]
mod tests {
    use intents_spec::Address;

    use super::*;

    #[test]
    fn each_kind_each_call_and_each_version_gives_another_output() {
        let versions = IntentVersions { interface: Address([1; 32]), implementation: Address([2; 32]) };
        let swapped = IntentVersions { interface: versions.implementation, implementation: versions.interface };
        let outputs = [
            StoredCall::Unchecked(&[1, 2]),
            StoredCall::Unchecked(&[1, 3]),
            StoredCall::Execute { data: &[1, 2], versions: &versions },
            StoredCall::Execute { data: &[1, 3], versions: &versions },
            StoredCall::Execute { data: &[1, 2], versions: &swapped },
        ]
        .map(|call| call.output());

        for (at, output) in outputs.iter().enumerate() {
            assert!(outputs.iter().skip(at + 1).all(|other| other != output));
        }
    }

    #[test]
    fn an_execute_hashes_its_tag_its_data_then_its_versions() {
        let versions = IntentVersions { interface: Address([1; 32]), implementation: Address([2; 32]) };
        let preimage = [&[2u8][..], &[7, 8], &[1; 32], &[2; 32]].concat();

        assert_eq!(
            StoredCall::Execute { data: &[7, 8], versions: &versions }.output(),
            solana_sha256_hasher::hash(&preimage).to_bytes()
        );
    }
}
