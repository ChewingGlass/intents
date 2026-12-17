//! The intent that the stored check verifies when Squads runs it, read from the stored checks
//! alone. A vote hashes this intent with the instructions (`intents_engine::intent_output`), the
//! read gives it to a voter, and the check verifies it. All three call [`BoundIntent::of`], so what
//! a vote binds is what the check verifies. A stored message holds one check.

use intents_engine::CheckedBy;

use crate::check::{BadStoredCheck, StoredCheck};

/// The intent of a stored message's one check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundIntent<'a>(&'a [u8]);

impl<'a> BoundIntent<'a> {
    /// The intent of `checks`, every check of a message in order.
    pub fn of(checks: &[StoredCheck<'a>]) -> Result<Self, BadStoredCheck> {
        match checks {
            [check] => Ok(Self(check.intent)),
            _ => Err(BadStoredCheck),
        }
    }

    /// The intent that a vote takes as its output intent.
    pub fn intent(&self) -> &'a [u8] {
        self.0
    }

    pub fn checked_by(&self) -> CheckedBy<'a> {
        CheckedBy::Intent(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(intent: &[u8]) -> StoredCheck<'_> {
        StoredCheck {
            at: 0,
            built: 1,
            asserted: true,
            tables: 0,
            chain_len: 0,
            guarded: 0,
            expires_at: 0,
            rent_cap: 0,
            roles: &[],
            intent,
            outputs: &[],
            bumps: &[],
            builder_bumps: &[],
        }
    }

    #[test]
    fn one_check_holds_the_bound_intent() {
        let bound = BoundIntent::of(&[check(&[1])]).unwrap();

        assert_eq!(bound.intent(), &[1]);
        assert_eq!(bound.checked_by(), CheckedBy::Intent(&[1]));
    }

    #[test]
    fn refuses_no_check_and_two_checks() {
        assert_eq!(BoundIntent::of(&[check(&[1]), check(&[2])]), Err(BadStoredCheck));
        assert_eq!(BoundIntent::of(&[]), Err(BadStoredCheck));
    }
}
