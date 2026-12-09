//! The owner's signature of a text as a request carries it: base58, beside the `signedForm` that
//! names how the owner's wallet signed the text (`envelope_from_json`).

use sdp_intents_client::bunker::{self, Ed25519, OwnerScheme, OwnerSignatureBuf, SignedForm, TextSignature};
use sdp_intents_spec::Address;
use serde_json::Value;

use crate::ServiceError;

pub(crate) struct SignedText {
    signature: OwnerSignatureBuf,
    envelope: Vec<u8>,
}

impl SignedText {
    /// A request names the signature of an Ed25519 owner.
    pub(crate) fn read(signature: &str, signed_form: Option<&Value>) -> Result<Self, ServiceError> {
        let signature = bs58::decode(signature)
            .into_vec()
            .map_err(|_| ServiceError::invalid_request("the text's signature is not base58"))?;
        let envelope = bunker::envelope_from_json(signed_form).map_err(ServiceError::invalid_request)?;

        Ok(Self { signature: OwnerSignatureBuf::new(Ed25519::KIND, signature), envelope })
    }

    /// The signature when it is `owner`'s over `text` in its form. A signature of anything else
    /// fails as `refusal`.
    pub(crate) fn verified(&self, owner: &Address, text: &str, refusal: &str) -> Result<TextSignature<'_>, String> {
        let form = SignedForm::parse(&self.envelope).map_err(|error| format!("signedForm names {error}"))?;
        let signed = TextSignature { signature: self.signature.as_signature(), form };
        let message = signed.message(owner, text).map_err(|error| format!("the owner's wallet signed {error}"))?;

        match signed.signature.verify::<Ed25519>(&owner.0, &[&message]) {
            Ok(()) => Ok(signed),
            Err(_) => Err(refusal.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use sdp_intents_client::bunker::offchain::{v0_wire, MessageFormat};
    use sdp_intents_client::bunker::{signed_form_json, SignedForm};
    use sdp_intents_spec::Address;
    use serde_json::{json, Value};
    use solana_keypair::Keypair;
    use solana_signer::Signer;

    use super::SignedText;

    const TEXT: &str = "send 1 USDC to bob\nNonce: 0-abc";

    /// The owner's signature of `text` in an off-chain message v0 that names `signers`.
    fn enveloped(owner: &Keypair, signers: &[Address], text: &str) -> (String, Value) {
        let keys: Vec<[u8; 32]> = signers.iter().map(|signer| signer.0).collect();
        let wire = v0_wire(&[0; 32], MessageFormat::LimitedUtf8, &keys);
        let form = SignedForm::parse(&wire).unwrap();
        let content = [text.as_bytes()];
        let message = form.preamble(&keys[0], &content).unwrap().message(&content);
        let signature = bs58::encode(owner.sign_message(&message).as_ref()).into_string();

        (signature, signed_form_json(&form))
    }

    fn address(keypair: &Keypair) -> Address {
        Address(keypair.pubkey().to_bytes())
    }

    #[test]
    fn a_raw_or_enveloped_signature_of_the_text_verifies() {
        let owner = Keypair::new();
        let raw = bs58::encode(owner.sign_message(TEXT.as_bytes()).as_ref()).into_string();
        let (enveloped, form) = enveloped(&owner, &[address(&owner)], TEXT);

        assert!(SignedText::read(&raw, None).unwrap().verified(&address(&owner), TEXT, "refused").is_ok());
        assert!(SignedText::read(&raw, Some(&json!({ "kind": "text" })))
            .unwrap()
            .verified(&address(&owner), TEXT, "refused")
            .is_ok());
        assert!(SignedText::read(&enveloped, Some(&form)).unwrap().verified(&address(&owner), TEXT, "refused").is_ok());
        assert_eq!(
            SignedText::read(&enveloped, None).unwrap().verified(&address(&owner), TEXT, "refused").err(),
            Some("refused".to_owned())
        );
    }

    #[test]
    fn an_envelope_of_another_text_or_signer_is_refused() {
        let (owner, other) = (Keypair::new(), Keypair::new());
        let (another_text, form) = enveloped(&owner, &[address(&owner)], "send 2 USDC to bob");
        let signed = SignedText::read(&another_text, Some(&form)).unwrap();
        let refused = signed.verified(&address(&owner), TEXT, "refused").err();
        assert_eq!(refused, Some("refused".to_owned()));

        let (unnamed, form) = enveloped(&owner, &[address(&other)], TEXT);
        let signed = SignedText::read(&unnamed, Some(&form)).unwrap();
        let refused = signed.verified(&address(&owner), TEXT, "refused").err();
        assert!(refused.is_some_and(|error| error.contains("does not name the owner")));
    }
}
