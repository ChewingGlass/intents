//! The forms in which an owner's wallet signs a bunker's text: raw, or in a Solana off-chain message.

use anchor_v2_testing::{Keypair, Signer};
use sdp_intents_bunker_text::offchain::{v0_wire, v1_wire, MessageFormat, SignedForm};

/// How the owner's wallet signs a text in a test. Every form but the raw text sends an off-chain
/// message header beside the signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerForm {
    Raw,
    /// v0 in format 1, which names another signer before the owner.
    OffchainV0,
    /// v0 in format 0. The text's line feeds pass, as the Ledger app checks format 0.
    OffchainV0Ascii,
    OffchainV1,
    /// v0 of the text with one more character, which the program does not render.
    OtherText,
    /// v1 that names another signer and not the owner.
    OwnerNotNamed,
}

/// The request's envelope and the owner's signature of a text.
pub struct OwnerSigned {
    pub envelope: Vec<u8>,
    pub signature: [u8; 64],
}

/// An Ed25519 owner's signature as the instruction args carry it.
pub fn ed25519(signature: &[u8; 64]) -> bunker::OwnerSignatureArgs<'_> {
    bunker::OwnerSignatureArgs { kind: bunker::OWNER_ED25519, bytes: signature }
}

impl OwnerForm {
    pub const ALL: [Self; 6] =
        [Self::Raw, Self::OffchainV0, Self::OffchainV0Ascii, Self::OffchainV1, Self::OtherText, Self::OwnerNotNamed];

    /// The bunker's error for a text signed in this form, or `None` when the text runs.
    pub fn refusal(self) -> Option<Option<u32>> {
        match self {
            Self::Raw | Self::OffchainV0 | Self::OffchainV0Ascii | Self::OffchainV1 => None,
            Self::OtherText => Some(Some(6002)),
            Self::OwnerNotNamed => Some(Some(6013)),
        }
    }

    pub fn sign(self, owner: &Keypair, text: &str) -> OwnerSigned {
        let key = owner.pubkey().to_bytes();
        let other = [0xff; 32];
        let (envelope, signed_text, named) = match self {
            Self::Raw => {
                return OwnerSigned { envelope: Vec::new(), signature: owner.sign_message(text.as_bytes()).into() }
            }
            Self::OffchainV0 => (v0_wire(&[1; 32], MessageFormat::LimitedUtf8, &[other, key]), text.to_owned(), key),
            Self::OffchainV0Ascii => (v0_wire(&[1; 32], MessageFormat::RestrictedAscii, &[key]), text.to_owned(), key),
            Self::OffchainV1 => (v1_wire(&[key]), text.to_owned(), key),
            Self::OtherText => (v0_wire(&[1; 32], MessageFormat::LimitedUtf8, &[key]), format!("{text}."), key),
            Self::OwnerNotNamed => (v1_wire(&[other]), text.to_owned(), other),
        };
        let form = SignedForm::parse(&envelope).unwrap_or(SignedForm::Text);
        let content = [signed_text.as_bytes()];
        let message = form.preamble(&named, &content).map(|preamble| preamble.message(&content)).unwrap_or_default();

        OwnerSigned { envelope, signature: owner.sign_message(&message).into() }
    }
}
