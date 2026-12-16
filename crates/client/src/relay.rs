//! The owner's approval of a Vector text. A Vector intent that creates an account, such as the mint
//! of a launch, needs the signature of a key that the caller generated. That key signs only the
//! transaction whose owner text the caller approved ([`runs_only_approved_text`]).

use intents_check_call::vector::{HeldSignature, ReviewedVector, SignedVector};
use intents_message::WireMessage;
use intents_planner::Transaction;

use crate::ClientError;

/// The owner's approval of a Vector text: the reviewed form of the unsigned transaction that
/// `prepare` answered, and the owner's signature of the text that the review rendered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovedText {
    reviewed: ReviewedVector,
    signature: Vec<u8>,
}

impl ApprovedText {
    /// `reviewed` is the unsigned message whose text the caller reviewed and the owner signed.
    pub fn new(reviewed: &WireMessage, signature: Vec<u8>) -> Result<Self, ClientError> {
        let unsigned = reviewed.decode(&[])?;
        let reviewed = ReviewedVector::of_unsigned(&unsigned).map_err(|error| ClientError::Relay(error.to_string()))?;

        Ok(Self { reviewed, signature })
    }
}

/// Fails unless `transaction`, which `wire` holds, is the approved transaction with the owner's
/// signature where `held` says that its `Verify` reads it. A key that the caller generated then signs
/// only the operation that the owner's text names. In any other transaction, such as one with another
/// instruction, the key could act for someone else. The header lists no signer that no instruction names.
pub fn runs_only_approved_text(
    wire: &WireMessage,
    transaction: &Transaction,
    approved: &ApprovedText,
    held: &HeldSignature,
) -> Result<(), ClientError> {
    let refused = |reason: &str| ClientError::Relay(format!("the transaction is not the approved one: {reason}"));
    let signers = transaction.signers();
    let listed = wire.signers();
    if listed.len() != signers.len() || !listed.iter().all(|address| signers.contains(address)) {
        return Err(refused("its header lists another signer set"));
    }

    let signed = SignedVector::split(transaction, held).map_err(|error| refused(&error.to_string()))?;
    if signed.signature != approved.signature {
        return Err(refused("it holds another owner signature"));
    }

    match signed.reviewed == approved.reviewed {
        true => Ok(()),
        false => Err(refused("it differs from the reviewed transaction")),
    }
}
