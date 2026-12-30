//! The checks of the hooks: the delay and the cooldown of each step, and the spending limit of each
//! loss. The config's rules are sorted, so each lookup is a binary search. The held debts and the
//! used stamps fill a prefix of their tables, so each scan stops at the first free slot. Only a step
//! whose interface has a delay walks the counter's schedules, so the length of the list costs nothing
//! to any other step.

use anchor_lang::prelude::*;
use intents_accounts::ProgramHasher;
use intents_spec::registry::guard::schedule::remove;
use intents_spec::registry::guard::{Cap, DebtSlot, DebtV1, GuardConfig, MintRuleV1, StampV1, TimingRuleV1};
use intents_spec::registry::guard_hook::ClaimedStep;
use intents_spec::registry::scope_rule;
use intents_spec::wire::{Checked, DocumentIdV1, PodU64, Reserved};

use crate::error::GuardError;
use crate::holdings::Losses;

pub fn interface_key(id: &DocumentIdV1) -> [u8; 32] {
    scope_rule::interface_key::<ProgramHasher>(&id.publisher, &id.name_hash, id.version.major.get())
}

fn config_error(_: intents_spec::SpecError) -> Error {
    GuardError::BadConfig.into()
}

/// The schedule bytes of a counter while the before hook runs. A delayed run takes its schedule out,
/// so that no later run reuses it. A run without a delay leaves any schedule of its action in place.
/// That entry lets nothing run without a new text that the owner signs. A delay that comes back
/// starts later than the entry, so the entry does not count toward it.
pub struct LiveSchedules<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl<'a> LiveSchedules<'a> {
    pub fn new(bytes: &'a mut [u8]) -> Self {
        let len = bytes.len();

        Self { bytes, len }
    }

    /// The schedule time of the step's action, which this removes.
    pub fn take(&mut self, step: &ClaimedStep<'_>) -> Result<Option<u64>> {
        let live = self.bytes.get_mut(..self.len).ok_or(GuardError::WrongVersion)?;
        if live.is_empty() {
            return Ok(None);
        }

        let Some(action) = step.stated_action().map_err(|_| ProgramError::InvalidInstructionData)? else {
            return Ok(None);
        };
        let removed = remove(live, &action).map_err(|_| GuardError::WrongVersion)?;
        self.len = self.len.saturating_sub(removed.map_or(0, |removed| removed.len));

        Ok(removed.map(|removed| removed.scheduled_at))
    }

    /// The bytes that the removals freed at the end.
    pub fn freed(&self) -> usize {
        self.bytes.len().saturating_sub(self.len)
    }
}

/// The step's timing rule, or `None` for an interface that no rule names.
pub fn timing<'c>(config: &GuardConfig<'c>, key: &[u8; 32]) -> Result<Option<&'c TimingRuleV1>> {
    config.timing(key).map_err(config_error)
}

/// Fails unless the step's delay passed since `scheduled_at`, the schedule is not older than the
/// delay, and the cooldown passed since its stamp.
pub fn check_timing(
    timing: Option<&TimingRuleV1>,
    cooldowns: &[StampV1],
    key: &[u8; 32],
    scheduled_at: Option<u64>,
    now: u64,
) -> Result<()> {
    let Some(timing) = timing else { return Ok(()) };
    let delay = u64::from(timing.delay.get());
    if delay != 0 {
        let scheduled_at = scheduled_at.ok_or(GuardError::Delay)?;
        require!(timing.counts_schedule_at(scheduled_at), GuardError::ScheduledBeforeDelay);
        require!(now.saturating_sub(scheduled_at) >= delay, GuardError::Delay);
    }

    let used = cooldowns.iter().take_while(|stamp| stamp.key != [0; 32]);
    if let Some(stamp) = used.into_iter().find(|stamp| stamp.key == *key) {
        if now.saturating_sub(stamp.at.get()) < u64::from(timing.cooldown.get()) {
            return Err(GuardError::Cooldown.into());
        }
    }

    Ok(())
}

/// Stamps the step's cooldown. A stamp of an interface that the config no longer times is free for
/// reuse.
pub fn stamp_cooldown(config: &GuardConfig<'_>, cooldowns: &mut [StampV1], key: &[u8; 32], now: u64) -> Result<()> {
    let Some(timing) = config.timing(key).map_err(config_error)? else { return Ok(()) };
    if timing.cooldown.get() == 0 {
        return Ok(());
    }

    let index = prefix_slot(
        cooldowns,
        |stamp| stamp.key == [0; 32],
        |stamp| stamp.key == *key,
        |stamp| config.timing(&stamp.key).is_ok_and(|found| found.is_none()),
    )
    .ok_or(GuardError::Cooldown)?;
    let stamp = cooldowns.get_mut(index).ok_or(GuardError::Cooldown)?;
    *stamp = StampV1 { key: *key, at: PodU64::new(now) };

    Ok(())
}

/// The slot of the entry that `matches`, else of a `stale` one, else the first free slot. Used
/// slots form a prefix, so the scan stops at the first free one, and a new entry extends the prefix.
fn prefix_slot<T>(
    slots: &[T],
    is_free: impl Fn(&T) -> bool,
    matches: impl Fn(&T) -> bool,
    stale: impl Fn(&T) -> bool,
) -> Option<usize> {
    let used = slots.iter().position(&is_free).unwrap_or(slots.len());
    let prefix = slots.get(..used)?;

    prefix.iter().position(matches).or_else(|| prefix.iter().position(stale)).or((used < slots.len()).then_some(used))
}

pub fn charge(config: &GuardConfig<'_>, debts: &mut [DebtV1], losses: &Losses, now: u64) -> Result<()> {
    for loss in losses.iter() {
        let spent = loss.amount()?;
        if spent == 0 {
            continue;
        }

        let rule = match config.cap(&loss.mint).map_err(config_error)? {
            Cap::Unlimited => continue,
            Cap::Nothing => return Err(GuardError::SpendLimit.into()),
            Cap::Rule(rule) => rule,
        };
        let index = prefix_slot(
            debts,
            DebtV1::is_free,
            |debt| debt.holds(&loss.mint),
            |debt| config.listed(&debt.mint).is_ok_and(|found| found.is_none()),
        )
        .ok_or(GuardError::SpendLimit)?;
        let debt = debts.get_mut(index).ok_or(GuardError::SpendLimit)?;
        let consumed = match debt.holds(&loss.mint) {
            true => remaining_debt_ceil(debt, rule, now)?,
            false => 0,
        };
        let next = consumed.checked_add(spent).ok_or(ProgramError::ArithmeticOverflow)?;
        if next > rule.maximum(loss.before).map_err(config_error)? {
            return Err(GuardError::SpendLimit.into());
        }

        *debt = DebtV1 {
            mint: loss.mint,
            at: PodU64::new(now),
            amount: PodU64::new(u64::try_from(next).map_err(|_| ProgramError::ArithmeticOverflow)?),
            slot: Checked::new(DebtSlot::Held),
            reserved: Reserved::ZERO,
        };
    }

    Ok(())
}

fn remaining_debt_ceil(debt: &DebtV1, rule: &MintRuleV1, now: u64) -> Result<u128> {
    let window = u64::from(rule.window_seconds.get());
    let left = window.saturating_sub(now.saturating_sub(debt.at.get()));
    let weighted =
        u128::from(debt.amount.get()).checked_mul(u128::from(left)).ok_or(ProgramError::ArithmeticOverflow)?;

    weighted
        .checked_add(u128::from(window.saturating_sub(1)))
        .and_then(|value| value.checked_div(u128::from(window)))
        .ok_or(ProgramError::ArithmeticOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_is_the_match_then_a_stale_slot_then_the_first_free_one() {
        let slots = [1u8, 2, 3, 0, 0];
        let slot = |key: u8, stale: u8| prefix_slot(&slots, |s| *s == 0, |s| *s == key, |s| *s == stale);

        assert_eq!(slot(2, 9), Some(1));
        assert_eq!(slot(7, 3), Some(2));
        assert_eq!(slot(7, 9), Some(3));
        assert_eq!(prefix_slot(&[1u8, 2], |s| *s == 0, |s| *s == 7, |_| false), None);
    }
}
