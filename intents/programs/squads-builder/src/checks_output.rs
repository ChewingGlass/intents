//! The `checks` output of a proposal and of a vote: what checks a vault transaction when it runs.

use alloc::string::String;

use sdp_intents_render::{sol, utc_time};
use squads_builder_layout::NO_EXPIRY;

const NOT_CHECKED: &str = "nothing checks it when it runs";

/// What the stored checks of a transaction share. `expires_at` is the earliest expiry of its
/// checks, `rent_cap` the largest rent cap, and `asserted` whether every check writes the guards
/// that `assert_intent` evaluates.
pub struct StoredChecks {
    pub expires_at: u64,
    pub rent_cap: u64,
    pub asserted: bool,
}

impl StoredChecks {
    /// The text of a transaction with stored checks. It names the guarantees only when every
    /// segment is guarded, and the rent cap only when the vault may spend some. The guards bound
    /// every lamport that the vault loses beyond the stated outflows, rent or not.
    pub fn text(&self) -> String {
        let checked = match self.asserted {
            true => "the registry checks its instructions and guarantees again when it runs",
            false => "the registry checks its instructions again when it runs",
        };
        let rent = match (self.asserted, self.rent_cap) {
            (false, _) | (true, 0) => String::new(),
            (true, rent_cap) => {
                alloc::format!(", the vault loses at most {} SOL more than each intent states", sol(rent_cap))
            }
        };
        let expiry = match self.expires_at {
            NO_EXPIRY => String::new(),
            expires_at => alloc::format!(", and refuses it after {}", utc_time(expires_at)),
        };

        alloc::format!("{checked}{rent}{expiry}")
    }
}

pub fn not_checked() -> &'static str {
    NOT_CHECKED
}
