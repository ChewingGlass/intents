//! Where an ML-DSA-44 signature goes. A v1 transaction holds 4,096 bytes, so the signature goes inline
//! in `Verify` when the signed transaction still fits with it. Otherwise it goes in a signature buffer.

use intents_check_call::vector::SignatureSlot;
use intents_client::message::{MessageVersion, WireMessage};
use intents_planner::Transaction;

use crate::ServiceError;

pub(super) const ML_DSA_44_SIGNATURE_LEN: usize = 2_420;

/// Inline when the signed transaction of `signed_len` bytes holds the signature within `limit`.
pub(super) fn slot_for(signed_len: usize, limit: usize) -> SignatureSlot {
    match signed_len.saturating_add(ML_DSA_44_SIGNATURE_LEN) <= limit {
        true => SignatureSlot::Inline,
        false => SignatureSlot::Buffer,
    }
}

/// The slot for the transaction of a call built with an inline signature. `transaction` carries the
/// budget and the preamble that `submit` sets. A transaction with lookup tables is a v0 message, which
/// holds one packet, so it never holds the signature.
pub(super) fn slot_of(transaction: &Transaction, with_tables: bool) -> Result<SignatureSlot, ServiceError> {
    if with_tables {
        return Ok(SignatureSlot::Buffer);
    }

    let message = WireMessage::compile(transaction, intents_client::Blockhash::default(), MessageVersion::V1, &[])?;

    Ok(slot_for(message.signed_len(), message.size_limit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transaction_that_holds_the_signature_stays_inline() {
        assert_eq!(slot_for(4_096 - ML_DSA_44_SIGNATURE_LEN, 4_096), SignatureSlot::Inline);
    }

    #[test]
    fn a_transaction_over_the_limit_with_the_signature_uses_the_buffer() {
        assert_eq!(slot_for(4_096 - ML_DSA_44_SIGNATURE_LEN + 1, 4_096), SignatureSlot::Buffer);
        assert_eq!(slot_for(usize::MAX, 4_096), SignatureSlot::Buffer);
    }
}
