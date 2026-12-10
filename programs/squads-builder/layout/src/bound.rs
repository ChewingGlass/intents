//! The intent that each stored check verifies when Squads runs it, read from the stored checks
//! alone. A vote hashes these intents with the instructions (`sdp_intents_engine::intent_output`),
//! the read gives them to a voter, and each check verifies its own. All three call
//! [`BoundIntent::of`], so what a vote binds is what the check verifies.
//!
//! A message without a flow holds one check, whose intent is whole. A flow's first check holds the
//! flow's intent as its witness, and each check holds its step as the flow's build holds it. No
//! other check holds a witness. A witness does not by itself make a check a flow's step: the check
//! verifies a step only once the flow intent's own implementation version is a flow.

use alloc::vec::Vec;

use sdp_intents_engine::CheckedBy;

use crate::check::{BadStoredCheck, StoredCheck};

/// The intent that one stored check verifies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundIntent<'a> {
    /// The intent of the message's one check.
    Whole(&'a [u8]),
    /// The step at `position` of the flow whose intent the first check holds, as the flow's build
    /// holds it (`sdp_intents_spec::builder::StepIntent::read_tagged`).
    Step { flow_intent: &'a [u8], position: u8, step: &'a [u8] },
}

impl<'a> BoundIntent<'a> {
    /// The intent of `check`, the check at `position` of a message of `count` checks, whose first
    /// check is `first`.
    pub fn of(
        first: &StoredCheck<'a>,
        check: &StoredCheck<'a>,
        position: usize,
        count: usize,
    ) -> Result<Self, BadStoredCheck> {
        let witness_only_first = position == 0 || check.witness.is_empty();

        match (first.witness.is_empty(), witness_only_first) {
            (true, _) if count == 1 && position == 0 => Ok(Self::Whole(check.intent)),
            (false, true) => {
                let position = u8::try_from(position).map_err(|_| BadStoredCheck)?;

                Ok(Self::Step { flow_intent: first.witness, position, step: check.intent })
            }
            (true, _) | (false, false) => Err(BadStoredCheck),
        }
    }
}

/// The intents that the checks of one stored message verify, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundIntents<'a> {
    /// The flow's intent, or `None` when the one check's intent is whole.
    flow_intent: Option<&'a [u8]>,
    intents: Vec<&'a [u8]>,
}

impl<'a> BoundIntents<'a> {
    /// The intents of `checks`, every check of a message in order.
    pub fn of(checks: &[StoredCheck<'a>]) -> Result<Self, BadStoredCheck> {
        let first = checks.first().ok_or(BadStoredCheck)?;
        let bound = (0..)
            .zip(checks)
            .map(|(position, check)| BoundIntent::of(first, check, position, checks.len()))
            .collect::<Result<Vec<_>, _>>()?;
        let flow_intent = match bound.first() {
            Some(BoundIntent::Step { flow_intent, .. }) => Some(*flow_intent),
            Some(BoundIntent::Whole(_)) | None => None,
        };
        let intents = bound
            .iter()
            .map(|bound| match *bound {
                BoundIntent::Whole(intent) | BoundIntent::Step { step: intent, .. } => intent,
            })
            .collect();

        Ok(Self { flow_intent, intents })
    }

    /// The intent that a vote takes as its witness: the flow's, or the one check's.
    pub fn witness(&self) -> &'a [u8] {
        match (self.flow_intent, self.intents.first()) {
            (Some(flow_intent), _) => flow_intent,
            (None, Some(intent)) => intent,
            (None, None) => &[],
        }
    }

    pub fn checked_by(&self) -> CheckedBy<'_> {
        match (self.flow_intent, self.intents.as_slice()) {
            (Some(intent), steps) => CheckedBy::Flow { intent, steps },
            (None, [intent]) => CheckedBy::Intent(intent),
            (None, _) => CheckedBy::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check<'a>(intent: &'a [u8], witness: &'a [u8]) -> StoredCheck<'a> {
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
            witness,
        }
    }

    #[test]
    fn one_check_without_a_witness_holds_a_whole_intent() {
        let bound = BoundIntents::of(&[check(&[1], &[])]).unwrap();

        assert_eq!(bound.witness(), &[1]);
        assert_eq!(bound.checked_by(), CheckedBy::Intent(&[1]));
    }

    #[test]
    fn a_flow_binds_its_intent_and_each_step() {
        let bound = BoundIntents::of(&[check(&[1], &[9]), check(&[2], &[])]).unwrap();

        assert_eq!(bound.witness(), &[9]);
        assert_eq!(bound.checked_by(), CheckedBy::Flow { intent: &[9], steps: &[&[1], &[2]] });
    }

    /// Two whole intents, and a witness in a check after the first, have no one reading.
    #[test]
    fn refuses_two_whole_intents_and_a_later_witness() {
        assert_eq!(BoundIntents::of(&[check(&[1], &[]), check(&[2], &[])]), Err(BadStoredCheck));
        assert_eq!(BoundIntents::of(&[check(&[1], &[9]), check(&[2], &[8])]), Err(BadStoredCheck));
        assert_eq!(BoundIntents::of(&[]), Err(BadStoredCheck));
    }
}
