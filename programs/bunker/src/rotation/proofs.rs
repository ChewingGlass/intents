//! Kani harnesses of the new owner's witness and of the writer that takes it. Run them from
//! `programs` with `cargo kani -p bunker -Z stubbing`. They live in `rotation`, because only
//! `rotation` constructs a `ProvenOwner`.

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{BUNKER_HEADER_LEN, BUNKER_OWNER_KIND_OFFSET, BUNKER_OWNER_PROPOSAL_OFFSET};
use sdp_intents_owner_schemes::OwnerKind;

use super::{ProposalCommitment, ProposedOwner, ProvenOwner};
use crate::state::BunkerV1;

impl kani::Arbitrary for ProposalCommitment {
    fn any() -> Self {
        Self(kani::any())
    }
}

fn any_kind() -> OwnerKind {
    if kani::any() {
        OwnerKind::Ed25519
    } else {
        OwnerKind::MlDsa44
    }
}

/// A transaction signer proves only the proposed owner, and only an Ed25519 one.
#[kani::proof]
#[kani::unwind(33)]
fn only_the_proposed_ed25519_key_proves_by_signing() {
    let owner: [u8; 32] = kani::any();
    let signer: [u8; 32] = kani::any();
    let kind = any_kind();
    let proposed = ProposedOwner::new(Address::new_from_array(owner), kind, kani::any());

    let proven = ProvenOwner::signed_by(&proposed, &Address::new_from_array(signer));

    kani::cover!(proven.is_some(), "the proposed Ed25519 key proves");
    assert!(proven.is_some() == (kind == OwnerKind::Ed25519 && signer == owner));
    assert!(proven.is_none_or(|proven| proven.address().to_bytes() == owner && proven.kind() == kind));
}

/// `accept_owner` writes the owner and its kind and clears the proposal. No other byte of the
/// header changes.
#[kani::proof]
#[kani::unwind(433)]
fn the_owner_writer_changes_only_the_owner_and_the_proposal() {
    let before: [u8; BUNKER_HEADER_LEN] = kani::any();
    let owner: [u8; 32] = kani::any();
    let kind = any_kind();
    let mut bunker: BunkerV1 = bytemuck::cast(before);
    let proven = ProvenOwner { address: Address::new_from_array(owner), kind };

    bunker.accept_owner(&proven);
    let after: [u8; BUNKER_HEADER_LEN] = bytemuck::cast(bunker);
    let proposal = BUNKER_OWNER_PROPOSAL_OFFSET..BUNKER_OWNER_PROPOSAL_OFFSET + 32;

    for at in 0..BUNKER_HEADER_LEN {
        let expected = match at {
            0..32 => owner.get(at).copied(),
            BUNKER_OWNER_KIND_OFFSET => Some(kind.get()),
            _ if proposal.contains(&at) => Some(0),
            _ => before.get(at).copied(),
        };
        assert!(after.get(at).copied() == expected);
    }
}
