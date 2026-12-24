use anchor_lang::prelude::*;
use bytemuck::Zeroable;
use intents_accounts::ProgramHasher;
use intents_spec::registry::guard_hook::GuardStepV2;
use intents_spec::registry::scope_rule;
use intents_spec::wire::{Checked, DocumentIdV1, PodU64};
use intents_spec::Address as SpecAddress;

use crate::code::DebtSlot;
use crate::error::GuardError;
use crate::holdings::Losses;
use crate::state::{ConfigV1, CounterV1, Debt, MintRule, Scheduled, Stamp};

pub fn interface_key(id: &DocumentIdV1) -> [u8; 32] {
    scope_rule::interface_key::<ProgramHasher>(&id.publisher, &id.name_hash, id.version.major.get())
}

pub fn check_timing(config: &ConfigV1, counter: &CounterV1, step: &GuardStepV2, now: u64) -> Result<()> {
    let key = interface_key(&step.interface);
    let Some(timing) = config.timing(&key)? else { return Ok(()) };
    let delay = u64::from(timing.delay.get());
    if delay != 0 {
        let stamp = counter
            .scheduled
            .iter()
            .find(|stamp| stamp.key == step.digest && !stamp.is_expired(now))
            .ok_or(GuardError::Delay)?;
        if now.saturating_sub(stamp.at.get()) < delay {
            return Err(GuardError::Delay.into());
        }
    }

    if let Some(stamp) = counter.cooldowns.iter().find(|stamp| stamp.key == key) {
        if now.saturating_sub(stamp.at.get()) < u64::from(timing.cooldown.get()) {
            return Err(GuardError::Cooldown.into());
        }
    }

    Ok(())
}

pub fn complete(counter: &mut CounterV1, step: &GuardStepV2, now: u64) -> Result<()> {
    let key = interface_key(&step.interface);
    let Some(timing) = counter.config.timing(&key)? else { return Ok(()) };
    if timing.delay.get() != 0 {
        let stamp = counter.scheduled.iter_mut().find(|stamp| stamp.key == step.digest).ok_or(GuardError::Delay)?;
        *stamp = Scheduled::zeroed();
    }

    if timing.cooldown.get() != 0 {
        let live = counter.cooldowns.iter().position(|stamp| stamp.key == key);
        let free = || {
            counter
                .cooldowns
                .iter()
                .position(|stamp| counter.config.timing(&stamp.key).is_ok_and(|found| found.is_none()))
        };
        let index = live.or_else(free).ok_or(GuardError::Cooldown)?;
        let stamp = counter.cooldowns.get_mut(index).ok_or(GuardError::Cooldown)?;
        *stamp = Stamp { key, at: PodU64::new(now) };
    }

    Ok(())
}

pub fn charge(config: &ConfigV1, debts: &mut [Debt], losses: &Losses, now: u64) -> Result<()> {
    for loss in losses.iter() {
        let spent = loss.amount()?;
        if spent == 0 {
            continue;
        }

        let rule = config.mint_rule(&loss.mint)?.ok_or(GuardError::SpendLimit)?;
        let debt = debt_slot(debts, config, loss.mint)?;
        let consumed = match debt.holds(&loss.mint) {
            true => remaining_debt_ceil(debt, rule, now)?,
            false => 0,
        };
        let next = consumed.checked_add(spent).ok_or(ProgramError::ArithmeticOverflow)?;
        if next > rule.maximum(loss.before)? {
            return Err(GuardError::SpendLimit.into());
        }

        *debt = Debt {
            mint: loss.mint,
            at: PodU64::new(now),
            amount: PodU64::new(u64::try_from(next).map_err(|_| ProgramError::ArithmeticOverflow)?),
            slot: Checked::new(DebtSlot::Held),
            reserved: [0; 7],
        };
    }

    Ok(())
}

fn debt_slot<'a>(debts: &'a mut [Debt], config: &ConfigV1, mint: SpecAddress) -> Result<&'a mut Debt> {
    let live = debts.iter().position(|debt| debt.holds(&mint));
    let free = || {
        debts.iter().position(|debt| {
            debt.slot.get() == Ok(DebtSlot::Free) || config.mint_rule(&debt.mint).is_ok_and(|found| found.is_none())
        })
    };
    let index = live.or_else(free).ok_or(GuardError::SpendLimit)?;

    debts.get_mut(index).ok_or(GuardError::SpendLimit.into())
}

fn remaining_debt_ceil(debt: &Debt, rule: &MintRule, now: u64) -> Result<u128> {
    let window = u64::from(rule.window_seconds.get());
    let left = window.saturating_sub(now.saturating_sub(debt.at.get()));
    let weighted =
        u128::from(debt.amount.get()).checked_mul(u128::from(left)).ok_or(ProgramError::ArithmeticOverflow)?;

    weighted
        .checked_add(u128::from(window.saturating_sub(1)))
        .and_then(|value| value.checked_div(u128::from(window)))
        .ok_or(ProgramError::ArithmeticOverflow)
}
