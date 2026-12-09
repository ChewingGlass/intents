use anchor_lang::accounts::Slab;
use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{
    BunkerNonces, Lane, ScopeEntry, ScopeMode, SignatureHash, BUNKER_EPOCH_OFFSET, BUNKER_HEADER_LEN,
    BUNKER_LANES_OFFSET, BUNKER_OWNER_KIND_OFFSET, BUNKER_SCOPE_ENTRIES_OFFSET, BUNKER_SCOPE_MODE_OFFSET, LANES,
    SCOPE_ENTRY_LEN,
};
use sdp_intents_owner_schemes::{Ed25519, MlDsa44, OwnerKind, OwnerScheme};

use crate::BunkerError;

pub const BUNKER_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_SEED;
pub const VAULT_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_VAULT_SEED;
pub const BUNKER_VERSION: u8 = 2;
/// `owner` is an Ed25519 key. The bunker verifies a text by the kind that it records.
pub const OWNER_ED25519: u8 = Ed25519::KIND;
/// `owner` is the SHA-256 of an ML-DSA-44 key. The key's account is at the PDA of
/// [`OWNER_KEY_SEED`], this kind and `owner`.
pub const OWNER_ML_DSA_44: u8 = MlDsa44::KIND;
pub const OWNER_KEY_SEED: &[u8] = sdp_intents_bunker_text::OWNER_KEY_SEED;

/// A bunker's account: this header, then its scope's entries sorted by key.
pub type Bunker = Slab<BunkerV2, ScopeEntry>;

/// A bunker, at the PDA of `"bunker"` and its owner. Each text that the owner signs names the
/// nonce of one lane (`sdp_intents_bunker_text::BunkerNonces`). `scope_mode` is a
/// `sdp_intents_bunker_text::ScopeMode`.
#[account]
#[repr(C)]
pub struct BunkerV2 {
    pub owner: Address,
    pub version: u8,
    pub owner_kind: u8,
    pub epoch: [u8; 32],
    pub lanes: [[u8; 32]; LANES],
    pub bump: u8,
    pub vault_bump: u8,
    pub scope_mode: u8,
    pub reserved: [u8; 3],
}

const _: () = {
    assert!(core::mem::size_of::<BunkerV2>() == BUNKER_HEADER_LEN);
    assert!(core::mem::align_of::<BunkerV2>() == 1);
    assert!(core::mem::offset_of!(BunkerV2, owner) == 0);
    assert!(core::mem::offset_of!(BunkerV2, version) == 32);
    assert!(core::mem::offset_of!(BunkerV2, owner_kind) == BUNKER_OWNER_KIND_OFFSET);
    assert!(core::mem::offset_of!(BunkerV2, epoch) == BUNKER_EPOCH_OFFSET);
    assert!(core::mem::offset_of!(BunkerV2, lanes) == BUNKER_LANES_OFFSET);
    assert!(core::mem::offset_of!(BunkerV2, bump) == 322);
    assert!(core::mem::offset_of!(BunkerV2, vault_bump) == 323);
    assert!(core::mem::offset_of!(BunkerV2, scope_mode) == BUNKER_SCOPE_MODE_OFFSET);
    assert!(core::mem::offset_of!(BunkerV2, reserved) == 325);
    assert!(core::mem::size_of::<ScopeEntry>() == SCOPE_ENTRY_LEN);
    assert!(core::mem::align_of::<ScopeEntry>() == 1);
    assert!(Bunker::space_for(0) == 8 + BUNKER_SCOPE_ENTRIES_OFFSET);
    assert!(Bunker::space_for(2) == 8 + BUNKER_SCOPE_ENTRIES_OFFSET + 2 * SCOPE_ENTRY_LEN);
};

impl BunkerV2 {
    /// The only bunker that this program reads: version 2, a known owner kind, a known scope mode,
    /// and zero reserved bytes.
    pub fn is_current(&self) -> bool {
        self.version == BUNKER_VERSION
            && OwnerKind::try_from(self.owner_kind).is_ok()
            && ScopeMode::try_from(self.scope_mode).is_ok()
            && self.reserved == [0; 3]
    }

    pub fn nonces(&self) -> BunkerNonces {
        BunkerNonces { epoch: self.epoch, lanes: self.lanes }
    }

    pub fn set_lane(&mut self, lane: Lane, value: [u8; 32]) {
        *lane.entry_mut(&mut self.lanes) = value;
    }

    /// Moves every lane past its nonce after the text that `signature` signs changes the vault's
    /// own book. No other text signed before the change can then run.
    pub fn move_every_lane(&mut self, signature: &SignatureHash) {
        self.lanes = self.nonces().lanes_after_book_change(signature);
    }

    /// The scheme that verifies the owner's signatures.
    pub fn owner_kind(&self) -> Result<OwnerKind> {
        OwnerKind::try_from(self.owner_kind).map_err(|_| BunkerError::WrongVersion.into())
    }

    pub fn scope_mode(&self) -> Result<ScopeMode> {
        ScopeMode::try_from(self.scope_mode).map_err(|_| BunkerError::WrongVersion.into())
    }

    /// A new bunker of `owner` at `bunker`, with the nonces that `open` writes and an open scope.
    pub fn opened(
        owner: Address,
        kind: OwnerKind,
        bunker: &Address,
        slot_hash: &[u8; 32],
        bump: u8,
        vault_bump: u8,
    ) -> Self {
        let nonces = BunkerNonces::opened(&sdp_intents_spec::Address(bunker.to_bytes()), slot_hash);

        Self {
            owner,
            version: BUNKER_VERSION,
            owner_kind: kind.get(),
            epoch: nonces.epoch,
            lanes: nonces.lanes,
            bump,
            vault_bump,
            scope_mode: ScopeMode::Open.get(),
            reserved: [0; 3],
        }
    }
}
