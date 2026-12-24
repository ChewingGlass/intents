//! The guard's state for one wallet under one scope: the holdings at the start of the open `execute`
//! call, the debts of the spending limits, the cooldown stamps and the scheduled intents.

use anchor_lang::prelude::*;
use bytemuck::{Pod, Zeroable};
use intents_spec::wire::{Checked, PodU64};
use intents_spec::Address as SpecAddress;

use super::{ConfigV1, Versioned, MAX_MINTS, MAX_SCHEDULED, MAX_TIMINGS, MAX_TRACKED, VERSION};
use crate::code::{CallPhase, CloseAuthority, DebtSlot, TokenKind};
use crate::error::GuardError;

pub const COUNTER_TAG: &[u8; 8] = b"GrdUseV1";
pub const COUNTER_LEN: usize = 8 + core::mem::size_of::<CounterV1>();

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Holding {
    pub mint: SpecAddress,
    pub lamports: PodU64,
    pub tokens: PodU64,
    pub delegate: SpecAddress,
    pub allowance: PodU64,
    pub token_kind: Checked<TokenKind, 1>,
    pub closes: Checked<CloseAuthority, 1>,
    pub reserved: [u8; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Debt {
    pub mint: SpecAddress,
    pub at: PodU64,
    pub amount: PodU64,
    pub slot: Checked<DebtSlot, 1>,
    pub reserved: [u8; 7],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Stamp {
    pub key: [u8; 32],
    pub at: PodU64,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Scheduled {
    pub key: [u8; 32],
    pub at: PodU64,
    pub expires: PodU64,
}

impl Scheduled {
    pub fn is_expired(&self, now: u64) -> bool {
        self.expires.get() <= now
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct CounterV1 {
    pub version: u8,
    pub phase: Checked<CallPhase, 1>,
    pub step_count: u8,
    pub reserved: [u8; 5],
    pub scope: SpecAddress,
    pub wallet: SpecAddress,
    pub tracked_hash: [u8; 32],
    pub slot: PodU64,
    pub config: ConfigV1,
    pub holdings: [Holding; MAX_TRACKED],
    pub debts: [Debt; MAX_MINTS],
    pub cooldowns: [Stamp; MAX_TIMINGS],
    pub scheduled: [Scheduled; MAX_SCHEDULED],
}

impl Versioned for CounterV1 {
    fn is_valid(&self) -> bool {
        self.version == VERSION && self.reserved == [0; 5]
    }
}

impl Debt {
    /// Whether the slot holds a debt of `mint`.
    pub fn holds(&self, mint: &SpecAddress) -> bool {
        self.slot.get() == Ok(DebtSlot::Held) && self.mint == *mint
    }
}

impl CounterV1 {
    pub fn phase(&self) -> core::result::Result<CallPhase, intents_spec::SpecError> {
        self.phase.get()
    }

    pub fn scope_address(&self) -> Address {
        Address::new_from_array(self.scope.0)
    }

    pub fn wallet_address(&self) -> Address {
        Address::new_from_array(self.wallet.0)
    }

    pub fn schedule(&mut self, key: [u8; 32], now: u64, window_seconds: u32) -> Result<()> {
        let live = self.scheduled.iter().any(|entry| entry.key == key && !entry.is_expired(now));
        require!(!live, GuardError::AlreadyScheduled);

        let expires = now.checked_add(u64::from(window_seconds)).ok_or(ProgramError::ArithmeticOverflow)?;
        let index = self
            .scheduled
            .iter()
            .position(|entry| entry.key == key)
            .or_else(|| self.scheduled.iter().position(|entry| entry.is_expired(now)))
            .ok_or(GuardError::ScheduleFull)?;
        let slot = self.scheduled.get_mut(index).ok_or(GuardError::ScheduleFull)?;
        *slot = Scheduled { key, at: PodU64::new(now), expires: PodU64::new(expires) };

        Ok(())
    }

    pub fn cancel(&mut self, key: &[u8; 32]) -> Result<()> {
        let slot = self.scheduled.iter_mut().find(|entry| &entry.key == key).ok_or(GuardError::NotScheduled)?;
        *slot = Scheduled::zeroed();

        Ok(())
    }
}

impl Owner for CounterV1 {
    const OWNER: Address = crate::ID;
}

impl Discriminator for CounterV1 {
    const DISCRIMINATOR: &'static [u8] = COUNTER_TAG;
}

const _: () = {
    assert!(core::mem::size_of::<Holding>() == 96);
    assert!(core::mem::size_of::<Debt>() == 56);
    assert!(core::mem::size_of::<Stamp>() == 40);
    assert!(core::mem::size_of::<Scheduled>() == 48);
    assert!(core::mem::size_of::<CounterV1>() == 8_152);
    assert!(core::mem::align_of::<CounterV1>() == 1);
    assert!(core::mem::offset_of!(CounterV1, wallet) == 40);
    assert!(core::mem::offset_of!(CounterV1, tracked_hash) == 72);
    assert!(core::mem::offset_of!(CounterV1, holdings) == 856);
    assert!(COUNTER_LEN <= 10_240);
};
