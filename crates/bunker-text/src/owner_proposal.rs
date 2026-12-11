//! A bunker's owner changes in two steps. An admin call proposes a new owner, and the bunker stores
//! only the commitment of the proposal ([`OwnerProposal::commitment`]). The new owner then accepts
//! it with its own proof. The commitment binds the bunker's epoch after the proposal, so each later
//! admin call cancels the proposal, and so does an accept.

use alloc::format;
use alloc::string::String;

use sdp_intents_owner_schemes::OwnerKind;
use sdp_intents_render::{base58, network_name};
use sdp_intents_spec::Address;

use crate::nonce::hash;

/// The longest time from a proposal to its expiry: seven days.
pub const LONGEST_PROPOSAL_SECONDS: u64 = 7 * 24 * 60 * 60;

const OWNER_PROPOSAL_TAG: &[u8] = b"sdp-bunker/owner-proposal";

/// A proposal of `owner`, of `kind`, as the owner of `bunker` until `expires_at`. `epoch` is the
/// bunker's epoch after the proposal moves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnerProposal<'a> {
    pub bunker: &'a Address,
    pub owner: &'a Address,
    pub kind: OwnerKind,
    pub expires_at: u64,
    pub epoch: &'a [u8; 32],
}

impl OwnerProposal<'_> {
    /// The 32 bytes that the bunker stores. Each field has a fixed length, so no two proposals
    /// share their bytes. Zero bytes mean that the bunker holds no proposal.
    pub fn commitment(&self) -> [u8; 32] {
        let expires_at = self.expires_at.to_le_bytes();

        hash(&[OWNER_PROPOSAL_TAG, &self.bunker.0, &self.owner.0, &[self.kind.get()], &expires_at, self.epoch])
    }
}

/// Whether a proposal made at `now` may expire at `expires_at`: after `now`, and at most
/// [`LONGEST_PROPOSAL_SECONDS`] after it.
pub fn proposal_expiry_in_bounds(now: u64, expires_at: u64) -> bool {
    now < expires_at && expires_at <= now.saturating_add(LONGEST_PROPOSAL_SECONDS)
}

/// The text that a new owner of a kind that cannot sign a transaction signs to accept a proposal.
/// The commitment names the bunker, the owner and the epoch, so the text accepts only this
/// proposal, once.
pub fn bunker_accept_owner_text(cluster: &str, bunker: &Address, commitment: &[u8; 32]) -> String {
    format!(
        "accept ownership of bunker {}\n\nNetwork: {}\nProposal: {}",
        base58(bunker),
        network_name(cluster),
        base58(&Address(*commitment))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUNKER: Address = Address([5; 32]);
    const OWNER: Address = Address([6; 32]);

    fn proposal() -> OwnerProposal<'static> {
        OwnerProposal { bunker: &BUNKER, owner: &OWNER, kind: OwnerKind::MlDsa44, expires_at: 1_000, epoch: &[7; 32] }
    }

    #[test]
    fn the_longest_proposal_is_seven_days() {
        assert_eq!(LONGEST_PROPOSAL_SECONDS, 604_800);
        assert!(proposal_expiry_in_bounds(100, 100 + 604_800));
        assert!(!proposal_expiry_in_bounds(100, 100 + 604_801));
        assert!(!proposal_expiry_in_bounds(100, 100));
        assert!(!proposal_expiry_in_bounds(u64::MAX, u64::MAX));
    }

    /// Each field moves the commitment, so an accept of one proposal never accepts another.
    #[test]
    fn each_field_moves_the_commitment() {
        let base = proposal().commitment();
        let other = Address([9; 32]);
        let changed = [
            OwnerProposal { bunker: &other, ..proposal() },
            OwnerProposal { owner: &other, ..proposal() },
            OwnerProposal { kind: OwnerKind::Ed25519, ..proposal() },
            OwnerProposal { expires_at: 1_001, ..proposal() },
            OwnerProposal { epoch: &[8; 32], ..proposal() },
        ];

        assert_ne!(base, [0; 32]);
        assert!(changed.iter().all(|proposal| proposal.commitment() != base));
    }

    /// The wallet pins the same bytes (`apps/wallet/src/devnet/rotation.test.ts`).
    #[test]
    fn the_commitment_hashes_the_tag_then_each_field() {
        let expected =
            hash(&[b"sdp-bunker/owner-proposal", &[5; 32], &[6; 32], &[1], &1_000u64.to_le_bytes(), &[7; 32]]);
        let hex: alloc::string::String = expected.iter().map(|byte| format!("{byte:02x}")).collect();

        assert_eq!(proposal().commitment(), expected);
        assert_eq!(hex, "b7206ee63834715ec8a8eab0302b43ee9cf83bfa5544496fd747e686ed706207");
    }

    #[test]
    fn the_accept_text_names_the_bunker_the_network_and_the_commitment() {
        let text = bunker_accept_owner_text("devnet", &BUNKER, &[0; 32]);

        assert_eq!(
            text,
            format!(
                "accept ownership of bunker {}\n\nNetwork: Devnet\nProposal: 11111111111111111111111111111111",
                base58(&BUNKER)
            )
        );
    }
}
