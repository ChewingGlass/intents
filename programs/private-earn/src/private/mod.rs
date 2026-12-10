//! Private spend instructions for local tests (`DESIGN.md`, 4.17).
//! One shared PDA owns the notes for all owners.
//! Each proof binds the text and the notes to the owner's registered keys.
//! The program uses the seeded test verifiers.

pub(crate) mod proof;

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::RecentSlot;
use sdp_intents_inner_intent::slot_hash;

use crate::error::PrivateEarnError;

/// The seed of the PDA that owns every bunker owner's notes.
pub const OWNER_SEED: &[u8] = b"owner";

#[cfg(feature = "devnet")]
pub const CLUSTER: &str = "devnet";
#[cfg(all(feature = "testnet", not(feature = "devnet")))]
pub const CLUSTER: &str = "testnet";
#[cfg(not(any(feature = "devnet", feature = "testnet")))]
pub const CLUSTER: &str = "mainnet";

/// The slot that a spend's text names, which the SlotHashes sysvar must still hold
/// (`sdp_intents_inner_intent::slot_hash`).
pub(crate) fn recent_slot(sysvar: &AccountView, slot: u64) -> Result<RecentSlot> {
    let hash = slot_hash(sysvar, slot).map_err(ProgramError::from)?.ok_or(PrivateEarnError::StaleText)?;

    Ok(RecentSlot { slot, hash })
}
