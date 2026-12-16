//! Where an ML-DSA-44 signature goes. A v1 transaction holds 4,096 bytes, so the signature goes inline
//! in `Verify` when the signed transaction still fits with it. Otherwise it goes in a signature buffer.

use intents_client::message::{MessageVersion, WireMessage};
use intents_planner::Transaction;

use crate::ServiceError;

pub(super) const ML_DSA_44_SIGNATURE_LEN: usize = 2_420;

/// Whether the signed transaction of `signed_len` bytes holds the signature within `limit`.
pub(super) fn holds_inline(signed_len: usize, limit: usize) -> bool {
    signed_len.saturating_add(ML_DSA_44_SIGNATURE_LEN) <= limit
}

/// Whether the transaction of a call built with an inline signature holds the signature. `transaction` carries the
/// budget and the preamble that `submit` sets. A transaction with lookup tables is a v0 message, which
/// holds one packet, so it never holds the signature.
pub(super) fn holds_inline_signature(transaction: &Transaction, with_tables: bool) -> Result<bool, ServiceError> {
    if with_tables {
        return Ok(false);
    }

    let message = WireMessage::compile(transaction, intents_client::Blockhash::default(), MessageVersion::V1, &[])?;

    Ok(holds_inline(message.signed_len(), message.size_limit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transaction_that_holds_the_signature_stays_inline() {
        assert!(holds_inline(4_096 - ML_DSA_44_SIGNATURE_LEN, 4_096));
    }

    #[test]
    fn a_transaction_over_the_limit_with_the_signature_uses_the_buffer() {
        assert!(!holds_inline(4_096 - ML_DSA_44_SIGNATURE_LEN + 1, 4_096));
        assert!(!holds_inline(usize::MAX, 4_096));
    }
}
