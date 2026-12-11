//! The owner changes in two steps (`sdp_intents_bunker_text::OwnerProposal`). `propose_owner`, an
//! admin call, stores the commitment of a proposal. `accept_owner` checks the proposal and the new
//! owner's proof, and only then lists the bunker under the new key. So no authority lists a bunker
//! under a key without that key's proof. The two constructors of [`ProvenOwner`] are in this module.

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::offchain::SignedForm;
use sdp_intents_bunker_text::{bunker_accept_owner_text, OwnerProposal};
use sdp_intents_owner_schemes::OwnerKind;
use sdp_intents_spec::Address as SpecAddress;

use crate::owner_signature::{self, OwnerSignatureArgs, SigningOwner};
use crate::state::BunkerV1;
use crate::{BunkerError, CLUSTER};

#[cfg(kani)]
mod proofs;

/// The commitment of a proposal of the bunker at `bunker`, with the bunker's current epoch.
pub(crate) struct ProposalCommitment([u8; 32]);

impl ProposalCommitment {
    pub(crate) fn of(bunker: &Address, epoch: &[u8; 32], proposed: &ProposedOwner) -> Self {
        let bunker = SpecAddress(bunker.to_bytes());
        let owner = SpecAddress(proposed.address.to_bytes());
        let proposal = OwnerProposal {
            bunker: &bunker,
            owner: &owner,
            kind: proposed.kind,
            expires_at: proposed.expires_at,
            epoch,
        };

        ProposalCommitment(proposal.commitment())
    }

    pub(crate) fn bytes(&self) -> [u8; 32] {
        self.0
    }
}

/// An owner, its kind and the expiry of its proposal, as a call's args name them.
pub(crate) struct ProposedOwner {
    address: Address,
    kind: OwnerKind,
    expires_at: u64,
}

impl ProposedOwner {
    pub(crate) fn new(address: Address, kind: OwnerKind, expires_at: u64) -> Self {
        Self { address, kind, expires_at }
    }
}

/// Proof that the proposal that the bunker stores names this owner and that the owner controls its
/// key. [`ProvenOwner::signed`] and [`ProvenOwner::by_text`] make the only ones.
pub(crate) struct ProvenOwner {
    address: Address,
    kind: OwnerKind,
}

/// A proposal that the bunker at `bunker` stores and that has not expired at `now`.
pub(crate) struct StoredProposal {
    owner: ProposedOwner,
    commitment: [u8; 32],
}

impl StoredProposal {
    /// The stored proposal, when `proposed` is the owner, the kind and the expiry that it commits to.
    /// A bunker with no proposal stores zero bytes, which no commitment equals.
    pub(crate) fn read(bunker: &BunkerV1, address: &Address, proposed: ProposedOwner, now: u64) -> Result<Self> {
        let commitment = ProposalCommitment::of(address, &bunker.epoch, &proposed).bytes();
        require!(commitment == *bunker.owner_proposal(), BunkerError::NoOwnerProposal);
        require!(now < proposed.expires_at, BunkerError::ProposalExpiry);

        Ok(StoredProposal { owner: proposed, commitment })
    }

    pub(crate) fn commitment(&self) -> &[u8; 32] {
        &self.commitment
    }
}

impl ProvenOwner {
    /// An Ed25519 owner proves its key when it signs the transaction.
    pub(crate) fn signed(proposal: &StoredProposal, signer: &Signer) -> Result<Self> {
        Self::signed_by(&proposal.owner, signer.address()).ok_or(BunkerError::NewOwnerUnproven.into())
    }

    fn signed_by(proposed: &ProposedOwner, signer: &Address) -> Option<Self> {
        let signs = proposed.kind == OwnerKind::Ed25519 && proposed.address == *signer;

        signs.then_some(ProvenOwner { address: proposed.address, kind: proposed.kind })
    }

    /// An ML-DSA-44 owner cannot sign a transaction. It signs the accept text, which names the
    /// commitment, so the signature accepts only this proposal. `key_account` is the complete key
    /// account that the `Accounts` struct derives from the proposed owner.
    pub(crate) fn by_text(
        proposal: &StoredProposal,
        bunker: &Address,
        key_account: &UncheckedAccount,
        signature: &OwnerSignatureArgs<'_>,
    ) -> Result<Self> {
        let ProposedOwner { address, kind, .. } = proposal.owner;
        require!(kind == OwnerKind::MlDsa44, BunkerError::NewOwnerUnproven);

        let text = bunker_accept_owner_text(CLUSTER, &SpecAddress(bunker.to_bytes()), &proposal.commitment);
        let owner = SigningOwner { address: &address, kind };
        owner_signature::verify_as(&owner, Some(key_account), &SignedForm::Text, signature, &[text.as_bytes()])?;

        Ok(ProvenOwner { address, kind })
    }

    pub(crate) fn address(&self) -> &Address {
        &self.address
    }

    pub(crate) fn kind(&self) -> OwnerKind {
        self.kind
    }
}
