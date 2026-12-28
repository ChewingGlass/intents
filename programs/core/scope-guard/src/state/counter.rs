//! What the instructions read and change in a counter: its scope, wallet and phase, and its
//! scheduled intent digests.

use anchor_lang::prelude::*;
use bytemuck::Zeroable;
use intents_spec::registry::guard::{CallPhase, GuardCounterDocParts, ScheduledV1};
use intents_spec::wire::PodU64;

use super::{counter_state, Counter};
use crate::error::GuardError;

/// The fields of a counter that an accounts struct checks.
pub struct CounterIdentity {
    pub scope: Address,
    pub wallet: Address,
    pub phase: core::result::Result<CallPhase, intents_spec::SpecError>,
}

/// The scope, the wallet and the phase of `counter`. A counter that does not read has none.
pub fn counter_identity(counter: &Counter) -> Result<CounterIdentity> {
    let state = counter_state(counter)?;
    let fixed = state.fixed_part();

    Ok(CounterIdentity {
        scope: Address::new_from_array(fixed.scope.0),
        wallet: Address::new_from_array(fixed.wallet.0),
        phase: fixed.phase.get(),
    })
}

/// Schedules `key` until `window_seconds` after `now`, in its own expired slot or a free one.
pub fn schedule(parts: &mut GuardCounterDocParts<'_>, key: [u8; 32], now: u64, window_seconds: u32) -> Result<()> {
    let scheduled = &mut *parts.scheduled;
    let live = scheduled.iter().any(|entry| entry.key == key && !entry.is_expired(now));
    require!(!live, GuardError::AlreadyScheduled);

    let expires = now.checked_add(u64::from(window_seconds)).ok_or(ProgramError::ArithmeticOverflow)?;
    let index = scheduled
        .iter()
        .position(|entry| entry.key == key)
        .or_else(|| scheduled.iter().position(|entry| entry.is_expired(now)))
        .ok_or(GuardError::ScheduleFull)?;
    let slot = scheduled.get_mut(index).ok_or(GuardError::ScheduleFull)?;
    *slot = ScheduledV1 { key, at: PodU64::new(now), expires: PodU64::new(expires) };

    Ok(())
}

pub fn cancel(parts: &mut GuardCounterDocParts<'_>, key: &[u8; 32]) -> Result<()> {
    let slot = parts.scheduled.iter_mut().find(|entry| &entry.key == key).ok_or(GuardError::NotScheduled)?;
    *slot = ScheduledV1::zeroed();

    Ok(())
}
