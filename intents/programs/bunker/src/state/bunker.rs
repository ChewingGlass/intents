use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{BunkerNonces, Lane, BUNKER_EPOCH_OFFSET, BUNKER_LANES_OFFSET, BUNKER_V1_LEN, LANES};

pub const BUNKER_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_SEED;
pub const VAULT_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_VAULT_SEED;
pub const BUNKER_VERSION: u8 = 1;
/// `owner` is an Ed25519 key. A later kind can name a post-quantum key by its hash, and the bunker
/// verifies a text by the kind that it records.
pub const OWNER_ED25519: u8 = 0;

/// A bunker, at the PDA of `"bunker"` and its owner. Each text that the owner signs names the
/// nonce of one lane (`sdp_intents_bunker_text::BunkerNonces`).
#[account]
#[repr(C)]
pub struct BunkerV1 {
    pub owner: Address,
    pub version: u8,
    pub owner_kind: u8,
    pub epoch: [u8; 32],
    pub lanes: [[u8; 32]; LANES],
    pub bump: u8,
    pub vault_bump: u8,
    pub reserved: [u8; 4],
}

const _: () = {
    assert!(core::mem::size_of::<BunkerV1>() == BUNKER_V1_LEN);
    assert!(core::mem::align_of::<BunkerV1>() == 1);
    assert!(core::mem::offset_of!(BunkerV1, owner) == 0);
    assert!(core::mem::offset_of!(BunkerV1, version) == 32);
    assert!(core::mem::offset_of!(BunkerV1, owner_kind) == 33);
    assert!(core::mem::offset_of!(BunkerV1, epoch) == BUNKER_EPOCH_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, lanes) == BUNKER_LANES_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, bump) == 322);
    assert!(core::mem::offset_of!(BunkerV1, vault_bump) == 323);
    assert!(core::mem::offset_of!(BunkerV1, reserved) == 324);
};

impl BunkerV1 {
    /// The only bunker that this program reads: version 1, an Ed25519 owner, and zero reserved bytes.
    pub fn is_current(&self) -> bool {
        self.version == BUNKER_VERSION && self.owner_kind == OWNER_ED25519 && self.reserved == [0; 4]
    }

    pub fn nonces(&self) -> BunkerNonces {
        BunkerNonces { epoch: self.epoch, lanes: self.lanes }
    }

    pub fn set_lane(&mut self, lane: Lane, value: [u8; 32]) {
        *lane.entry_mut(&mut self.lanes) = value;
    }

    /// A new bunker of `owner` at `bunker`, with the nonces that `open` writes.
    pub fn opened(owner: Address, bunker: &Address, slot_hash: &[u8; 32], bump: u8, vault_bump: u8) -> Self {
        let nonces = BunkerNonces::opened(&sdp_intents_spec::Address(bunker.to_bytes()), slot_hash);

        Self {
            owner,
            version: BUNKER_VERSION,
            owner_kind: OWNER_ED25519,
            epoch: nonces.epoch,
            lanes: nonces.lanes,
            bump,
            vault_bump,
            reserved: [0; 4],
        }
    }
}
