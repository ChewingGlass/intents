//! A bunker's nonces (`programs/bunker`). The bunker keeps an epoch and eight lanes. A text names
//! one lane's nonce, which hashes the lane and the epoch, so texts on different lanes land in any
//! order. A text that runs moves its lane, and a cancel of every text moves the epoch, which moves
//! every lane's nonce at once. A text that changes the vault's own book also moves every lane. Each
//! next value hashes the nonce with the hash of the owner's signature, so a moved nonce never comes
//! back. The rule is the same for every owner kind.

use sdp_intents_owner_schemes::OwnerSignature;
use sdp_intents_render::base58;
use sdp_intents_spec::Address;

/// The lanes of a bunker, and so the texts that can wait to run at one time.
pub const LANES: usize = 8;

/// Where `BunkerV2` (`programs/bunker`) holds the owner's kind, the epoch, the lanes and the scope's
/// mode, and the size of that header, all without its 8-byte discriminator. The program asserts each
/// one at compile time.
pub const BUNKER_OWNER_KIND_OFFSET: usize = 33;
pub const BUNKER_EPOCH_OFFSET: usize = 34;
pub const BUNKER_LANES_OFFSET: usize = 66;
pub const BUNKER_SCOPE_MODE_OFFSET: usize = 324;
pub const BUNKER_HEADER_LEN: usize = 328;

const LANE_NONCE_TAG: &[u8] = b"sdp-bunker/nonce";
const EPOCH_NONCE_TAG: &[u8] = b"sdp-bunker/epoch-nonce";
const NEXT_LANE_TAG: &[u8] = b"sdp-bunker/lane";
const NEXT_EPOCH_TAG: &[u8] = b"sdp-bunker/epoch";

/// A lane of a bunker, 0 to 7. Each lane names one entry of the eight, so reading a lane cannot
/// miss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    L0,
    L1,
    L2,
    L3,
    L4,
    L5,
    L6,
    L7,
}

impl TryFrom<u8> for Lane {
    type Error = BadLane;

    fn try_from(lane: u8) -> Result<Self, BadLane> {
        Self::ALL.into_iter().find(|candidate| candidate.get() == lane).ok_or(BadLane)
    }
}

impl Lane {
    pub const ALL: [Self; LANES] = [Self::L0, Self::L1, Self::L2, Self::L3, Self::L4, Self::L5, Self::L6, Self::L7];

    pub fn get(self) -> u8 {
        match self {
            Self::L0 => 0,
            Self::L1 => 1,
            Self::L2 => 2,
            Self::L3 => 3,
            Self::L4 => 4,
            Self::L5 => 5,
            Self::L6 => 6,
            Self::L7 => 7,
        }
    }

    /// The lane's entry of `lanes`.
    pub fn entry(self, lanes: &[[u8; 32]; LANES]) -> &[u8; 32] {
        let [l0, l1, l2, l3, l4, l5, l6, l7] = lanes;

        match self {
            Self::L0 => l0,
            Self::L1 => l1,
            Self::L2 => l2,
            Self::L3 => l3,
            Self::L4 => l4,
            Self::L5 => l5,
            Self::L6 => l6,
            Self::L7 => l7,
        }
    }

    pub fn entry_mut(self, lanes: &mut [[u8; 32]; LANES]) -> &mut [u8; 32] {
        let [l0, l1, l2, l3, l4, l5, l6, l7] = lanes;

        match self {
            Self::L0 => l0,
            Self::L1 => l1,
            Self::L2 => l2,
            Self::L3 => l3,
            Self::L4 => l4,
            Self::L5 => l5,
            Self::L6 => l6,
            Self::L7 => l7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadLane;

/// The SHA-256 of the bytes of the owner's signature that moves a nonce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignatureHash([u8; 32]);

impl SignatureHash {
    pub fn of(signature: OwnerSignature<'_>) -> Self {
        Self(hash(&[signature.bytes()]))
    }
}

/// The nonce that a text on `lane` names: `Nonce: <lane>-<value>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneNonce {
    pub lane: Lane,
    pub value: [u8; 32],
}

impl LaneNonce {
    pub fn text(&self) -> alloc::string::String {
        alloc::format!("{}-{}", self.lane.get(), base58(&Address(self.value)))
    }

    /// The lane's value after the text that names this nonce runs, or after a cancel of the lane.
    pub fn next(&self, signature: &SignatureHash) -> [u8; 32] {
        hash(&[NEXT_LANE_TAG, &self.value, &signature.0])
    }
}

/// The nonce that a settings change or a cancel of every text names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EpochNonce(pub [u8; 32]);

impl EpochNonce {
    pub fn text(&self) -> alloc::string::String {
        base58(&Address(self.0))
    }

    /// The epoch after the settings change or the cancel that names this nonce.
    pub fn next(&self, signature: &SignatureHash) -> [u8; 32] {
        hash(&[NEXT_EPOCH_TAG, &self.0, &signature.0])
    }
}

/// The epoch and the lanes that a bunker's account holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BunkerNonces {
    pub epoch: [u8; 32],
    pub lanes: [[u8; 32]; LANES],
}

impl BunkerNonces {
    /// The nonces of a bunker that `open` writes. The epoch names the bunker's account, so no two
    /// bunkers share a nonce, and the newest slot hash when it opens, so a bunker at the same
    /// address on another chain or a local fork does not share one either.
    pub fn opened(bunker: &Address, slot_hash: &[u8; 32]) -> Self {
        Self { epoch: hash(&[NEXT_EPOCH_TAG, &bunker.0, slot_hash]), lanes: [[0; 32]; LANES] }
    }

    pub fn lane_nonce(&self, lane: Lane) -> LaneNonce {
        let value = lane.entry(&self.lanes);

        LaneNonce { lane, value: hash(&[LANE_NONCE_TAG, &[lane.get()], value, &self.epoch]) }
    }

    pub fn epoch_nonce(&self) -> EpochNonce {
        EpochNonce(hash(&[EPOCH_NONCE_TAG, &self.epoch]))
    }

    /// The lanes after the text that `signature` signs changes the vault's own book. Each lane moves
    /// past the nonce that it holds, and the epoch stays.
    pub fn lanes_after_book_change(&self, signature: &SignatureHash) -> [[u8; 32]; LANES] {
        Lane::ALL.map(|lane| self.lane_nonce(lane).next(signature))
    }
}

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    solana_sha256_hasher::hashv(parts).to_bytes()
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    const BUNKER: Address = Address([5; 32]);

    fn signed() -> SignatureHash {
        SignatureHash::of(OwnerSignature::new(0, &[9; 64]))
    }

    #[test]
    fn a_lane_is_0_to_7() {
        assert_eq!(Lane::try_from(7).map(Lane::get), Ok(7));
        assert_eq!(Lane::try_from(8), Err(BadLane));
    }

    #[test]
    fn running_a_text_moves_only_its_lane() {
        let mut nonces = BunkerNonces::opened(&BUNKER, &[1; 32]);
        let [zero, one] = [0, 1].map(|lane| Lane::try_from(lane).unwrap());
        let before = [nonces.lane_nonce(zero), nonces.lane_nonce(one)];

        *zero.entry_mut(&mut nonces.lanes) = before[0].next(&signed());

        assert_ne!(nonces.lane_nonce(zero), before[0]);
        assert_eq!(nonces.lane_nonce(one), before[1]);
    }

    #[test]
    fn moving_the_epoch_moves_every_lane() {
        let mut nonces = BunkerNonces::opened(&BUNKER, &[1; 32]);
        let lanes = Lane::ALL;
        let before: Vec<LaneNonce> = lanes.iter().map(|lane| nonces.lane_nonce(*lane)).collect();

        nonces.epoch = nonces.epoch_nonce().next(&signed());

        assert!(lanes.iter().zip(&before).all(|(lane, old)| nonces.lane_nonce(*lane) != *old));
    }

    #[test]
    fn a_book_change_moves_every_lane_and_keeps_the_epoch() {
        let nonces = BunkerNonces::opened(&BUNKER, &[1; 32]);
        let moved = BunkerNonces { lanes: nonces.lanes_after_book_change(&signed()), ..nonces };

        assert_eq!(moved.epoch, nonces.epoch);
        assert!(Lane::ALL.iter().all(|lane| moved.lane_nonce(*lane) != nonces.lane_nonce(*lane)));
        assert_eq!(*Lane::L3.entry(&moved.lanes), nonces.lane_nonce(Lane::L3).next(&signed()));
    }

    #[test]
    fn two_bunkers_never_share_a_nonce() {
        let lane = Lane::try_from(0).unwrap();

        assert_ne!(
            BunkerNonces::opened(&BUNKER, &[1; 32]).lane_nonce(lane),
            BunkerNonces::opened(&Address([6; 32]), &[1; 32]).lane_nonce(lane)
        );
    }

    #[test]
    fn the_same_bunker_opened_after_another_slot_has_other_nonces() {
        let lane = Lane::L0;

        assert_ne!(
            BunkerNonces::opened(&BUNKER, &[1; 32]).lane_nonce(lane),
            BunkerNonces::opened(&BUNKER, &[2; 32]).lane_nonce(lane)
        );
    }

    #[test]
    fn the_next_nonce_hashes_the_hash_of_the_signature() {
        let nonce = LaneNonce { lane: Lane::L0, value: [3; 32] };
        let signature = hash(&[&[9; 64]]);

        assert_eq!(nonce.next(&signed()), hash(&[NEXT_LANE_TAG, &[3; 32], &signature]));
        assert_eq!(EpochNonce([3; 32]).next(&signed()), hash(&[NEXT_EPOCH_TAG, &[3; 32], &signature]));
    }

    #[test]
    fn a_lane_nonce_reads_lane_dash_base58() {
        let nonce = LaneNonce { lane: Lane::try_from(3).unwrap(), value: [0; 32] };

        assert_eq!(nonce.text(), "3-11111111111111111111111111111111");
    }
}
