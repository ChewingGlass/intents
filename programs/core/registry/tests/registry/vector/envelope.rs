//! A Vector wallet runs its owner's text raw or inside a Solana off-chain message, as a wallet signs it
//! for a Ledger. `Verify` carries the message's header, and the verifier rebuilds the message around
//! the text that it renders.
#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use intents_check_call::vector::{bind_message, SignedTextError, VectorTransaction};
use intents_owner_schemes::offchain::{v0_wire, v1_wire, EnvelopeError, MessageFormat, SignedForm};
use intents_planner::{Budget, Transaction};

use super::host::{as_relayed, programs, relay_call, send_decoded};
use super::*;

/// A wallet that holds 3 SOL, and the call of a 1 SOL send from it.
struct Sending {
    setup: Setup,
    source: Address,
    call: VectorTransaction,
}

fn sending() -> Result<Sending, Failure> {
    let mut setup = Setup::new(definitions::SYSTEM_TRANSFER)?;
    let source = setup.wallet.system_address();
    setup.svm.airdrop(&source, 3 * SOL).map_err(|error| failure(format!("{error:?}")))?;
    let plan = setup.plan("system.token.transfer", source, Address::default(), SOL)?;
    let call = relay_call(&setup, &plan)?;

    Ok(Sending { setup, source, call })
}

impl Sending {
    /// The submit of an owner whose wallet signed the text in the message that `envelope` heads.
    fn signed_through(&self, envelope: Vec<u8>) -> Result<Transaction, Failure> {
        let signed = self.call.signed_text(envelope).map_err(|error| failure(error.into()))?;
        let signature: [u8; 64] = self.setup.owner.sign_message(signed.message()).into();

        self.bound(signed.transaction(&signature).map_err(failure)?)
    }

    /// A `Verify` that holds `envelope` and the owner's signature of `message`, as no checked
    /// envelope builds it.
    fn forged(&self, envelope: &[u8], message: &[u8]) -> Result<Transaction, Failure> {
        let signature: [u8; 64] = self.setup.owner.sign_message(message).into();
        let mut transaction = self.call.transaction.clone();
        let verify = transaction.instructions.first_mut().ok_or_else(|| failure("missing Verify".into()))?;
        let length = u16::try_from(envelope.len()).map_err(|error| failure(error.to_string()))?;
        verify.data.splice(2..4, length.to_le_bytes());
        verify.data.splice(4..4, envelope.iter().copied());
        verify.data.extend_from_slice(&signature);

        self.bound(transaction)
    }

    /// `transaction` as the service submits it without a relay: a v1 message whose `Verify` names the
    /// message account.
    fn bound(&self, mut transaction: Transaction) -> Result<Transaction, Failure> {
        transaction.budget = Budget { heap_size: transaction.budget.heap_size, ..Budget::MAXIMUM };
        let decoded = as_relayed(&self.setup, &transaction)?;
        bind_message(&mut transaction, &decoded, &programs(&self.setup).ed25519, &self.call.nonce).map_err(failure)?;

        as_relayed(&self.setup, &transaction)
    }

    fn refused(&mut self, transaction: &Transaction, error: impl Into<anchor_lang::Error>) {
        let failed = send_decoded(&mut self.setup, transaction).unwrap_err();

        assert_eq!(failed.error, format!("InstructionError(0, {:?})", error.into()), "{failed}");
        assert_eq!(lamports(&self.setup.svm, &self.source), 3 * SOL);
    }
}

/// The message that the first signer of `envelope` signs for `text`.
fn message_of(envelope: &[u8], text: &str) -> Result<Vec<u8>, Failure> {
    let form = SignedForm::parse(envelope).map_err(|error| failure(error.to_string()))?;
    let signers = match form {
        SignedForm::OffchainV0(header) => header.signers().keys(),
        SignedForm::OffchainV1(header) => header.signers().keys(),
        SignedForm::Text => &[],
    };
    let named = signers.first().ok_or_else(|| failure("the envelope names no signer".into()))?;
    let content = [text.as_bytes()];
    let preamble = form.preamble(named, &content).map_err(|error| failure(error.to_string()))?;

    Ok(preamble.message(&content))
}

#[test]
fn a_vector_wallet_runs_a_text_signed_raw_or_in_an_offchain_message() {
    for form in ["raw", "v0 format 1", "v0 format 0", "v1"] {
        let mut sending = sending().unwrap();
        let key = sending.setup.owner.pubkey().to_bytes();
        let envelope = match form {
            "v0 format 1" => v0_wire(&[2; 32], MessageFormat::LimitedUtf8, &[key, [0xff; 32]]),
            "v0 format 0" => v0_wire(&[2; 32], MessageFormat::RestrictedAscii, &[key]),
            "v1" => v1_wire(&[key]),
            _ => Vec::new(),
        };
        let transaction = sending.signed_through(envelope).unwrap();

        send_decoded(&mut sending.setup, &transaction).unwrap();
        assert_eq!(lamports(&sending.setup.svm, &sending.source), 2 * SOL, "{form}");
        assert_eq!(lamports(&sending.setup.svm, &sending.setup.recipient), 2 * SOL, "{form}");
    }
}

#[test]
fn an_offchain_message_of_another_text_is_refused() {
    let mut sending = sending().unwrap();
    let envelope = v0_wire(&[2; 32], MessageFormat::LimitedUtf8, &[sending.setup.owner.pubkey().to_bytes()]);
    let other = sending.call.text.signed.replacen("1 SOL", "2 SOL", 1);
    assert_ne!(other, sending.call.text.signed);

    let transaction = sending.forged(&envelope, &message_of(&envelope, &other).unwrap()).unwrap();
    sending.refused(&transaction, VectorTextError::WrongSignature);
}

#[test]
fn an_offchain_message_that_does_not_name_the_owner_is_refused() {
    let mut sending = sending().unwrap();
    let envelope = v1_wire(&[[0xff; 32]]);
    let checked = sending.call.signed_text(envelope.clone()).err();
    assert_eq!(checked, Some(SignedTextError::Envelope(EnvelopeError::OwnerNotSigner)));

    let transaction = sending.forged(&envelope, &message_of(&envelope, &sending.call.text.signed).unwrap()).unwrap();
    sending.refused(&transaction, ProgramError::InvalidInstructionData);
}
