//! The `checks` output of a proposal and of a vote: the bounds of the checks that a vault
//! transaction stores, each after a comma, so that a template places it after a clause. The nested
//! intent's `Checked:` line states what those checks cover, so the output is empty when they have
//! no bound to state.

use alloc::string::String;

use sdp_intents_render::{sol, utc_time};
use squads_builder_layout::NO_EXPIRY;

/// What the stored checks of a transaction share. `expires_at` is the earliest expiry of its
/// checks, `rent_cap` the largest rent cap, and `asserted` whether every check writes the guards
/// that `assert_intent` evaluates.
pub struct StoredChecks {
    pub expires_at: u64,
    pub rent_cap: u64,
    pub asserted: bool,
}

impl StoredChecks {
    /// The rent cap shows only when every segment is guarded and the vault may spend some. The
    /// guards bound every lamport that the vault loses beyond the stated outflows, rent or not.
    pub fn text(&self) -> String {
        let rent = match (self.asserted, self.rent_cap) {
            (false, _) | (true, 0) => String::new(),
            (true, rent_cap) => {
                alloc::format!(", the vault loses at most {} SOL more than each intent states", sol(rent_cap))
            }
        };
        let expiry = match self.expires_at {
            NO_EXPIRY => String::new(),
            expires_at => alloc::format!(", refused after {}", utc_time(expires_at)),
        };

        alloc::format!("{rent}{expiry}")
    }
}
