//! The owner's signature of a text as a request carries it: base58, beside the `signedForm` that
//! names how the owner's wallet signed the text (`envelope_from_json`). The request does not name
//! the owner's kind. The kind comes from the owner that the caller read from the chain.

use sdp_intents_client::bunker::{
    self, Ed25519, MlDsa44, OwnerKind, OwnerSignature, SignedForm, TextSignature, BUNKER_PROGRAM,
};
use sdp_intents_owner_schemes::ml_dsa_44::PreparedKeyBuf;
use sdp_intents_planner::Account;
use sdp_intents_spec::Address;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::ServiceError;

/// A bunker's owner as the chain records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OwnerKey {
    Ed25519(Address),
    /// `owner` is the SHA-256 of `public_key`, which the owner's key account holds
    /// (`bunker::stored_public_key`).
    MlDsa44 {
        owner: Address,
        public_key: Vec<u8>,
    },
}

impl OwnerKey {
    /// The owner of `kind`. An ML-DSA-44 owner reads its key from `key_account`, which must be the
    /// bunker's complete key account at the address that `owner` names.
    pub(crate) fn read(kind: OwnerKind, owner: Address, key_account: Option<&Account>) -> Result<Self, String> {
        match kind {
            OwnerKind::Ed25519 => Ok(Self::Ed25519(owner)),
            OwnerKind::MlDsa44 => {
                let account = key_account.ok_or("the owner has no key account")?;

                Self::ml_dsa_44(owner, &account.owner, &account.data)
            }
        }
    }

    /// An ML-DSA-44 owner whose key account has the program `account_owner` and holds `data`.
    pub(crate) fn ml_dsa_44(owner: Address, account_owner: &Address, data: &[u8]) -> Result<Self, String> {
        if *account_owner != BUNKER_PROGRAM {
            return Err("the owner's key account belongs to another program".to_owned());
        }

        let public_key = bunker::stored_public_key::<MlDsa44>(data)
            .map_err(|_| "the owner's key account is not a complete ML-DSA-44 key")?;

        Ok(Self::MlDsa44 { owner, public_key: public_key.to_vec() })
    }

    pub(crate) fn address(&self) -> &Address {
        match self {
            Self::Ed25519(owner) | Self::MlDsa44 { owner, .. } => owner,
        }
    }

    pub(crate) fn kind(&self) -> OwnerKind {
        match self {
            Self::Ed25519(_) => OwnerKind::Ed25519,
            Self::MlDsa44 { .. } => OwnerKind::MlDsa44,
        }
    }

    /// Whether `signed` is the owner's signature of the text, given in parts. An `Err` names a form
    /// or a key that cannot carry the owner's signature.
    pub(crate) fn verifies(&self, signed: &TextSignature<'_>, text: &[&[u8]]) -> Result<bool, String> {
        match self {
            Self::Ed25519(owner) => {
                let message = signed
                    .form
                    .preamble(&owner.0, text)
                    .map_err(|error| format!("the owner's wallet signed {error}"))?
                    .message(text);

                Ok(signed.signature.verify::<Ed25519>(&owner.0, &[&message]).is_ok())
            }
            Self::MlDsa44 { owner, public_key } => {
                if signed.form != SignedForm::Text {
                    return Err("an ML-DSA-44 owner signs the raw text only".to_owned());
                }

                if <[u8; 32]>::from(Sha256::digest(public_key)) != owner.0 {
                    return Err("the stored key is not the owner's key".to_owned());
                }

                let prepared =
                    PreparedKeyBuf::prepare(public_key).map_err(|_| "the stored key is invalid".to_owned())?;
                let identity = prepared.identity().map_err(|_| "the stored key is invalid".to_owned())?;

                Ok(signed.signature.verify::<MlDsa44>(identity, text).is_ok())
            }
        }
    }
}

pub(crate) struct SignedText {
    signature: Vec<u8>,
    envelope: Vec<u8>,
}

impl SignedText {
    pub(crate) fn read(signature: &str, signed_form: Option<&Value>) -> Result<Self, ServiceError> {
        let signature = bs58::decode(signature)
            .into_vec()
            .map_err(|_| ServiceError::invalid_request("the text's signature is not base58"))?;
        let envelope = bunker::envelope_from_json(signed_form).map_err(ServiceError::invalid_request)?;

        Ok(Self { signature, envelope })
    }

    /// The signature when it is `owner`'s over `text` in its form. A signature of anything else
    /// fails as `refusal`.
    pub(crate) fn verified(&self, owner: &OwnerKey, text: &str, refusal: &str) -> Result<TextSignature<'_>, String> {
        let form = SignedForm::parse(&self.envelope).map_err(|error| format!("signedForm names {error}"))?;
        let signed = TextSignature { signature: OwnerSignature::new(owner.kind().get(), &self.signature), form };

        match owner.verifies(&signed, &[text.as_bytes()])? {
            true => Ok(signed),
            false => Err(refusal.to_owned()),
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

    use super::{OwnerKey, SignedText};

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

        assert!(SignedText::read(&raw, None)
            .unwrap()
            .verified(&OwnerKey::Ed25519(address(&owner)), TEXT, "refused")
            .is_ok());
        assert!(SignedText::read(&raw, Some(&json!({ "kind": "text" })))
            .unwrap()
            .verified(&OwnerKey::Ed25519(address(&owner)), TEXT, "refused")
            .is_ok());
        assert!(SignedText::read(&enveloped, Some(&form))
            .unwrap()
            .verified(&OwnerKey::Ed25519(address(&owner)), TEXT, "refused")
            .is_ok());
        assert_eq!(
            SignedText::read(&enveloped, None)
                .unwrap()
                .verified(&OwnerKey::Ed25519(address(&owner)), TEXT, "refused")
                .err(),
            Some("refused".to_owned())
        );
    }

    #[test]
    fn an_envelope_of_another_text_or_signer_is_refused() {
        let (owner, other) = (Keypair::new(), Keypair::new());
        let (another_text, form) = enveloped(&owner, &[address(&owner)], "send 2 USDC to bob");
        let signed = SignedText::read(&another_text, Some(&form)).unwrap();
        let refused = signed.verified(&OwnerKey::Ed25519(address(&owner)), TEXT, "refused").err();
        assert_eq!(refused, Some("refused".to_owned()));

        let (unnamed, form) = enveloped(&owner, &[address(&other)], TEXT);
        let signed = SignedText::read(&unnamed, Some(&form)).unwrap();
        let refused = signed.verified(&OwnerKey::Ed25519(address(&owner)), TEXT, "refused").err();
        assert!(refused.is_some_and(|error| error.contains("does not name the owner")));
    }

    /// An ML-DSA-44 owner from a fixed seed, which signs the raw text.
    struct KeyOwner {
        public_key: [u8; 1_312],
        signature: [u8; 2_420],
    }

    impl KeyOwner {
        fn new(seed: u8, text: &str) -> Self {
            use fips204::traits::{KeyGen as _, SerDes as _, Signer as _};
            let (public_key, signing_key) = fips204::ml_dsa_44::KG::keygen_from_seed(&[seed; 32]);
            let signature = signing_key.try_sign_with_seed(&[7; 32], text.as_bytes(), &[]).unwrap();

            Self { public_key: public_key.into_bytes(), signature }
        }

        fn owner(&self) -> Address {
            use sha2::{Digest, Sha256};

            Address(Sha256::digest(self.public_key).into())
        }

        fn read(&self, signed_form: Option<&Value>) -> SignedText {
            SignedText::read(&bs58::encode(self.signature).into_string(), signed_form).unwrap()
        }
    }

    #[test]
    fn an_ml_dsa_44_signature_of_the_raw_text_verifies_with_the_stored_key() {
        let (owner, other) = (KeyOwner::new(42, TEXT), KeyOwner::new(43, TEXT));
        let address = owner.owner();
        let key = OwnerKey::MlDsa44 { owner: address, public_key: owner.public_key.to_vec() };
        let signed = owner.read(None);

        assert!(signed.verified(&key, TEXT, "refused").is_ok_and(|signed| signed.signature.kind() == 1));
        assert_eq!(signed.verified(&key, "send 2 USDC to bob", "refused").err(), Some("refused".to_owned()));
        assert_eq!(other.read(None).verified(&key, TEXT, "refused").err(), Some("refused".to_owned()));

        let other_key = OwnerKey::MlDsa44 { owner: address, public_key: other.public_key.to_vec() };
        let refused = signed.verified(&other_key, TEXT, "refused").err();
        assert_eq!(refused, Some("the stored key is not the owner's key".to_owned()));
    }

    #[test]
    fn an_ml_dsa_44_owner_signs_no_offchain_message() {
        let owner = KeyOwner::new(42, TEXT);
        let address = owner.owner();
        let key = OwnerKey::MlDsa44 { owner: address, public_key: owner.public_key.to_vec() };
        let (_, form) = enveloped(&Keypair::new(), &[address], TEXT);
        let refused = owner.read(Some(&form)).verified(&key, TEXT, "refused").err();

        assert_eq!(refused, Some("an ML-DSA-44 owner signs the raw text only".to_owned()));
    }

    /// The owner's key comes only from a complete key account of the bunker program.
    #[test]
    fn an_ml_dsa_44_owner_reads_only_a_complete_bunker_key_account() {
        use sdp_intents_client::bunker::{OwnerKeyHeaderV1, BUNKER_PROGRAM};

        let owner = KeyOwner::new(42, TEXT);
        let address = owner.owner();
        let data = [&OwnerKeyHeaderV1::new(1).to_bytes()[..], &owner.public_key, &[0; 20_544]].concat();
        let read = |program, data: &[u8]| OwnerKey::ml_dsa_44(address, &program, data);

        assert_eq!(
            read(BUNKER_PROGRAM, &data),
            Ok(OwnerKey::MlDsa44 { owner: address, public_key: owner.public_key.to_vec() })
        );
        assert!(read(Address([8; 32]), &data).is_err());
        assert!(read(BUNKER_PROGRAM, &data[..10_240]).is_err());
        assert!(OwnerKey::read(sdp_intents_client::bunker::OwnerKind::MlDsa44, address, None).is_err());
    }
}
