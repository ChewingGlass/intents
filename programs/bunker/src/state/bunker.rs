use anchor_lang::accounts::Slab;
use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{
    BunkerNonces, ConfigAuthority, Lane, MessageAge, ScopeEntry, ScopeMode, SignatureHash, BUNKER_BUMP_OFFSET,
    BUNKER_CONFIG_AUTHORITY_OFFSET, BUNKER_CREATE_KEY_OFFSET, BUNKER_EPOCH_OFFSET, BUNKER_HEADER_LEN,
    BUNKER_LANES_OFFSET, BUNKER_MAXIMUM_AGE_OFFSET, BUNKER_OWNER_KIND_OFFSET, BUNKER_OWNER_PROPOSAL_OFFSET,
    BUNKER_RESERVED_LEN, BUNKER_RESERVED_OFFSET, BUNKER_SCOPE_ENTRIES_OFFSET, BUNKER_SCOPE_MODE_OFFSET,
    BUNKER_VERSION_OFFSET, LANES, SCOPE_ENTRY_LEN,
};
use sdp_intents_owner_schemes::{Ed25519, MlDsa44, OwnerKind, OwnerScheme};

use crate::admin::AdminApproved;
use crate::owner_signature::{OwnerApproved, SigningOwner};
use crate::rotation::{ProposalCommitment, ProvenOwner};
use crate::BunkerError;

pub const BUNKER_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_SEED;
pub const VAULT_SEED: &[u8] = sdp_intents_bunker_text::BUNKER_VAULT_SEED;
pub const DEFAULT_VAULT_INDEX: u8 = sdp_intents_bunker_text::DEFAULT_VAULT_INDEX;
pub const BUNKER_VERSION: u8 = sdp_intents_bunker_text::BUNKER_VERSION;
/// `owner` is an Ed25519 key. The bunker verifies a text by the kind that it records.
pub const OWNER_ED25519: u8 = Ed25519::KIND;
/// `owner` is the SHA-256 of an ML-DSA-44 key. The key's account is at the PDA of
/// [`OWNER_KEY_SEED`], this kind and `owner`.
pub const OWNER_ML_DSA_44: u8 = MlDsa44::KIND;
pub const OWNER_KEY_SEED: &[u8] = sdp_intents_bunker_text::OWNER_KEY_SEED;

/// A bunker's account: this header, then its scope's entries sorted by key.
pub type Bunker = Slab<BunkerV1, ScopeEntry>;

/// The longest window of the owner's texts, as the bunker stores it: the seconds of a
/// [`MessageAge`], little-endian. [`BunkerV1::is_current`] refuses a value outside its bounds.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable, IdlType)]
pub struct StoredMessageAge {
    seconds: [u8; 4],
}

impl From<MessageAge> for StoredMessageAge {
    fn from(age: MessageAge) -> Self {
        Self { seconds: age.to_le_bytes() }
    }
}

impl StoredMessageAge {
    pub fn get(self) -> Result<MessageAge> {
        MessageAge::try_from(u32::from_le_bytes(self.seconds)).map_err(|_| BunkerError::WrongVersion.into())
    }
}

/// A bunker, at the PDA of `"bunker"` and `create_key`. Its vaults are at the PDAs of `"vault"`, the
/// bunker and an index. Each text that the owner signs names the nonce of one lane
/// (`sdp_intents_bunker_text::BunkerNonces`). `scope_mode` is a `sdp_intents_bunker_text::ScopeMode`.
///
/// `owner`, `owner_kind`, `config_authority` and `owner_proposal` are private. Only writers that take
/// a witness of a verified owner signature, of an admitted signer, or of a proven new owner change
/// them.
#[account]
#[repr(C)]
pub struct BunkerV1 {
    owner: Address,
    pub version: u8,
    owner_kind: u8,
    pub epoch: [u8; 32],
    pub lanes: [[u8; 32]; LANES],
    pub bump: u8,
    pub scope_mode: u8,
    pub max_message_age: StoredMessageAge,
    pub create_key: Address,
    /// A [`ConfigAuthority`], which [`BunkerV1::config_authority`] reads.
    config_authority: Address,
    /// The commitment of the pending owner (`sdp_intents_bunker_text::OwnerProposal`), or zero bytes.
    owner_proposal: [u8; 32],
    pub reserved: [u8; BUNKER_RESERVED_LEN],
}

const _: () = {
    assert!(core::mem::size_of::<BunkerV1>() == BUNKER_HEADER_LEN);
    assert!(core::mem::align_of::<BunkerV1>() == 1);
    assert!(core::mem::size_of::<StoredMessageAge>() == 4);
    assert!(core::mem::align_of::<StoredMessageAge>() == 1);
    assert!(core::mem::offset_of!(BunkerV1, owner) == 0);
    assert!(core::mem::offset_of!(BunkerV1, version) == BUNKER_VERSION_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, owner_kind) == BUNKER_OWNER_KIND_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, epoch) == BUNKER_EPOCH_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, lanes) == BUNKER_LANES_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, bump) == BUNKER_BUMP_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, scope_mode) == BUNKER_SCOPE_MODE_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, max_message_age) == BUNKER_MAXIMUM_AGE_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, create_key) == BUNKER_CREATE_KEY_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, config_authority) == BUNKER_CONFIG_AUTHORITY_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, owner_proposal) == BUNKER_OWNER_PROPOSAL_OFFSET);
    assert!(core::mem::offset_of!(BunkerV1, reserved) == BUNKER_RESERVED_OFFSET);
    assert!(core::mem::size_of::<ScopeEntry>() == SCOPE_ENTRY_LEN);
    assert!(core::mem::align_of::<ScopeEntry>() == 1);
    assert!(Bunker::space_for(0) == 8 + BUNKER_SCOPE_ENTRIES_OFFSET);
    assert!(Bunker::space_for(2) == 8 + BUNKER_SCOPE_ENTRIES_OFFSET + 2 * SCOPE_ENTRY_LEN);
};

impl BunkerV1 {
    /// The only bunker that this program reads: version 1, a known owner kind, a known scope mode,
    /// a message age in its bounds, and zero reserved bytes.
    pub fn is_current(&self) -> bool {
        self.version == BUNKER_VERSION
            && OwnerKind::try_from(self.owner_kind).is_ok()
            && ScopeMode::try_from(self.scope_mode).is_ok()
            && self.max_message_age.get().is_ok()
            && self.reserved == [0; BUNKER_RESERVED_LEN]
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

    /// The Ed25519 key, or the SHA-256 of a stored key.
    pub fn owner(&self) -> &Address {
        &self.owner
    }

    /// The scheme that verifies the owner's signatures.
    pub fn owner_kind(&self) -> Result<OwnerKind> {
        OwnerKind::try_from(self.owner_kind).map_err(|_| BunkerError::WrongVersion.into())
    }

    /// The stored byte of [`Self::owner_kind`], a seed of the owner's key account.
    pub fn owner_kind_byte(&self) -> &u8 {
        &self.owner_kind
    }

    pub fn config_authority(&self) -> ConfigAuthority {
        ConfigAuthority::read(&self.config_authority.to_bytes())
    }

    pub fn owner_proposal(&self) -> &[u8; 32] {
        &self.owner_proposal
    }

    /// Records the proposal that `commitment` names, in place of any earlier one.
    pub(crate) fn propose_owner(&mut self, commitment: &ProposalCommitment, _approved: &AdminApproved) {
        self.owner_proposal = commitment.bytes();
    }

    pub(crate) fn clear_owner_proposal(&mut self, _approved: &AdminApproved) {
        self.owner_proposal = [0; 32];
    }

    /// Makes the proven owner the owner, and clears the proposal that it accepted.
    pub(crate) fn accept_owner(&mut self, owner: &ProvenOwner) {
        self.owner = *owner.address();
        self.owner_kind = owner.kind().get();
        self.owner_proposal = [0; 32];
    }

    pub(crate) fn set_config_authority(&mut self, authority: ConfigAuthority, _approved: &AdminApproved) {
        self.config_authority = Address::new_from_array(authority.stored());
    }

    pub fn scope_mode(&self) -> Result<ScopeMode> {
        ScopeMode::try_from(self.scope_mode).map_err(|_| BunkerError::WrongVersion.into())
    }

    /// A new bunker of `owner` at `bunker`, with the nonces that `open` writes, an open scope and the
    /// default message age. `_approved` is the owner's verified signature of the open text.
    pub(crate) fn opened(
        owner: &SigningOwner<'_>,
        create_key: Address,
        bunker: &Address,
        slot_hash: &[u8; 32],
        bump: u8,
        _approved: &OwnerApproved,
    ) -> Self {
        let nonces = BunkerNonces::opened(&sdp_intents_spec::Address(bunker.to_bytes()), slot_hash);

        Self {
            owner: *owner.address,
            version: BUNKER_VERSION,
            owner_kind: owner.kind.get(),
            epoch: nonces.epoch,
            lanes: nonces.lanes,
            bump,
            scope_mode: ScopeMode::Open.get(),
            max_message_age: MessageAge::DEFAULT.into(),
            create_key,
            config_authority: Address::new_from_array(ConfigAuthority::Owner.stored()),
            owner_proposal: [0; 32],
            reserved: [0; BUNKER_RESERVED_LEN],
        }
    }
}
