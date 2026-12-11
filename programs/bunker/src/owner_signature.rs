use alloc::vec::Vec;

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::offchain::SignedForm;
use sdp_intents_bunker_text::{OwnerKey, SignatureHash};
use sdp_intents_owner_schemes::ml_dsa_44::PreparedKey;
use sdp_intents_owner_schemes::{Ed25519, MlDsa44, OwnerKind, OwnerSignature, SchemeError};

use crate::state::BunkerV1;
use crate::BunkerError;

/// The owner's signature as the instruction args carry it: the owner kind, then the bytes. Only
/// the module of the kind in `sdp-intents-owner-schemes` reads the bytes.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct OwnerSignatureArgs<'a> {
    pub kind: u8,
    pub bytes: &'a [u8],
}

impl<'a> OwnerSignatureArgs<'a> {
    /// The signature, when its kind is the owner's. The signature's own kind never selects the
    /// scheme.
    fn of_kind(&self, kind: OwnerKind) -> Result<OwnerSignature<'a>> {
        require!(self.kind == kind.get(), BunkerError::WrongOwnerKind);

        Ok(OwnerSignature::new(self.kind, self.bytes))
    }

    pub(crate) fn hash(&self) -> SignatureHash {
        SignatureHash::of(OwnerSignature::new(self.kind, self.bytes))
    }
}

/// The form of the owner's signature that a request names. An empty envelope is the raw text.
pub(crate) fn signed_form(envelope: &[u8]) -> Result<SignedForm<'_>> {
    SignedForm::parse(envelope).map_err(|_| BunkerError::BadEnvelope.into())
}

/// The key that verifies an owner's signatures.
pub(crate) enum OwnerIdentity<'a> {
    Ed25519(&'a [u8; 32]),
    MlDsa44(&'a PreparedKey),
}

/// The owner whose signature an instruction verifies: the 32 bytes of `BunkerV1.owner`, and the kind
/// whose scheme verifies it.
pub(crate) struct SigningOwner<'a> {
    pub address: &'a Address,
    pub kind: OwnerKind,
}

impl<'a> SigningOwner<'a> {
    /// The owner that `bunker` records.
    pub fn of(bunker: &'a BunkerV1) -> Result<Self> {
        Ok(Self { address: bunker.owner(), kind: bunker.owner_kind()? })
    }
}

/// Proof that the owner's signature of the text verified in this execution. [`verify_as`] makes the
/// only one, after the owner's scheme accepts the signature. A vault signs only with one
/// (`state::ApprovedVault`), and `open` records an owner only with one.
pub(crate) struct OwnerApproved(());

/// Verifies the owner's signature of the text, given in parts, in `form` with the scheme of the
/// bunker's owner kind. `owner_key` is the key account that the instruction's `Accounts` struct
/// derives from the bunker and checks the owner of. An Ed25519 owner has none.
pub(crate) fn verify(
    bunker: &BunkerV1,
    owner_key: Option<&UncheckedAccount>,
    form: &SignedForm<'_>,
    signature: &OwnerSignatureArgs<'_>,
    text: &[&[u8]],
) -> Result<OwnerApproved> {
    verify_as(&SigningOwner::of(bunker)?, owner_key, form, signature, text)
}

/// [`verify`] for `owner`, which `open` takes from its args before the bunker records it.
pub(crate) fn verify_as(
    owner: &SigningOwner<'_>,
    owner_key: Option<&UncheckedAccount>,
    form: &SignedForm<'_>,
    signature: &OwnerSignatureArgs<'_>,
    text: &[&[u8]],
) -> Result<OwnerApproved> {
    let signature = signature.of_kind(owner.kind)?;
    let owner_bytes = owner.address.to_bytes();

    match (owner.kind, owner_key) {
        (OwnerKind::Ed25519, None) => verify_owner(OwnerIdentity::Ed25519(&owner_bytes), form, signature, text)?,
        (OwnerKind::MlDsa44, Some(key_account)) => {
            let data = key_account.account().try_borrow()?;
            let key = OwnerKey::<MlDsa44>::parse(&data).map_err(|_| BunkerError::WrongKeyAccount)?;
            let prepared = key.identity().map_err(|_| BunkerError::WrongKeyAccount)?;
            verify_owner(OwnerIdentity::MlDsa44(prepared), form, signature, text)?;
        }
        (OwnerKind::Ed25519, Some(_)) | (OwnerKind::MlDsa44, None) => return Err(BunkerError::WrongKeyAccount.into()),
    }

    Ok(OwnerApproved(()))
}

/// The owner signed the text, given in parts, as it is or inside the off-chain message that `form`
/// heads. The program renders the text, and rebuilds the message around it from the request's
/// header. The header names a 32-byte Ed25519 signer, so an ML-DSA-44 owner signs the raw text
/// only. `proofs.rs` checks the Ed25519 path. It is inlined, so the handler pays no extra call.
#[inline(always)]
pub(crate) fn verify_owner(
    identity: OwnerIdentity<'_>,
    form: &SignedForm<'_>,
    signature: OwnerSignature<'_>,
    text: &[&[u8]],
) -> core::result::Result<(), BunkerError> {
    let verified = match identity {
        OwnerIdentity::Ed25519(owner) => {
            let preamble = form.preamble(owner, text).map_err(|_| BunkerError::BadEnvelope)?;
            let message: Vec<&[u8]> = preamble.pieces().into_iter().chain(text.iter().copied()).collect();
            signature.verify::<Ed25519>(owner, &message)
        }
        OwnerIdentity::MlDsa44(prepared) => match form {
            SignedForm::Text => signature.verify::<MlDsa44>(prepared, text),
            SignedForm::OffchainV0(_) | SignedForm::OffchainV1(_) => return Err(BunkerError::BadEnvelope),
        },
    };

    verified.map_err(|error| match error {
        SchemeError::WrongKind => BunkerError::WrongOwnerKind,
        SchemeError::WrongSignature => BunkerError::WrongSignature,
        SchemeError::WrongKey => BunkerError::WrongKeyAccount,
    })
}
