//! The bounds of the checks that a vault transaction stores. A proposal states them in its `checks`
//! output, each after a comma. A vote states them as its optional `expiresAt` and `rentCap`
//! outputs, which its text prints in optional segments. The nested intent's `Checked:` line states
//! what those checks cover.

use alloc::string::String;
use alloc::vec::Vec;

use sdp_intents_render::{sol, utc_time};
use squads_builder_layout::NO_EXPIRY;

/// What the stored checks of a transaction share. `expires_at` is the earliest expiry of its
/// checks, and `rent_cap` the largest rent cap. Every check writes the guards that `end_intent`
/// evaluates, because `compile` and `coverage` refuse a check without assertions.
pub struct StoredChecks {
    pub expires_at: u64,
    pub rent_cap: u64,
}

impl StoredChecks {
    /// The rent cap shows only when the vault may spend some. The guards bound every lamport that
    /// the vault loses beyond the stated outflows, rent or not.
    pub fn text(&self) -> String {
        let rent = match self.rent_cap {
            0 => String::new(),
            rent_cap => {
                alloc::format!(", the vault loses at most {} SOL more than each intent states", sol(rent_cap))
            }
        };
        let expiry = match self.expires_at {
            NO_EXPIRY => String::new(),
            expires_at => alloc::format!(", refused after {}", utc_time(expires_at)),
        };

        alloc::format!("{rent}{expiry}")
    }

    /// A vote's `expiresAt` and `rentCap` outputs, each a borsh option of a `u64`. The rent cap is
    /// present only when the vault may spend some.
    pub fn vote_outputs(&self) -> Vec<u8> {
        let expires_at = (self.expires_at != NO_EXPIRY).then_some(self.expires_at);
        let rent_cap = (self.rent_cap > 0).then_some(self.rent_cap);

        [option(expires_at), option(rent_cap)].concat()
    }
}

/// A vote's `expiresAt` and `rentCap` outputs for a transaction that stores no checks: both absent.
pub const NO_VOTE_BOUNDS: [u8; 2] = [0, 0];

fn option(value: Option<u64>) -> Vec<u8> {
    match value {
        Some(value) => [&[1][..], &value.to_le_bytes()].concat(),
        None => alloc::vec![0],
    }
}
