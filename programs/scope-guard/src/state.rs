use anchor_lang::prelude::*;
use bytemuck::{Pod, Zeroable};
use sdp_intents_spec::scope::{Scope, GUARD_CONFIG_SEED, GUARD_COUNTER_SEED};
use sdp_intents_spec::wire::{PodU32, PodU64};
use sdp_intents_spec::{Address as SpecAddress, REGISTRY_PROGRAM};

use crate::code::{CloseAuthorityCode, MintMode, MintModeCode, TokenKindCode};

pub const VERSION: u8 = 1;
pub const CONFIG_TAG: &[u8; 8] = b"GrdCfgV1";
pub const COUNTER_TAG: &[u8; 8] = b"GrdUseV1";
pub const MAX_MINTS: usize = 8;
pub const MAX_TIMINGS: usize = 8;
pub const MAX_SCHEDULED: usize = 8;
pub const MAX_TRACKED: usize = 64;
pub const MAX_SCHEDULE_WINDOW_SECONDS: u32 = 30 * 24 * 60 * 60;

pub fn address(view: &AccountView) -> SpecAddress {
    SpecAddress(view.address().to_bytes())
}

pub fn registry_scope<'a>(view: &AccountView, bytes: &'a [u8]) -> Result<Scope<'a>> {
    require!(view.owner().as_ref() == REGISTRY_PROGRAM.0, ProgramError::InvalidAccountOwner);

    Scope::parse(bytes).map_err(|_| ProgramError::InvalidAccountData)
}

pub fn config_address(scope: &Address) -> (Address, u8) {
    Address::find_program_address(&[GUARD_CONFIG_SEED, scope.as_ref()], &crate::ID)
}

pub fn counter_address(scope: &Address, wallet: &Address) -> (Address, u8) {
    Address::find_program_address(&[GUARD_COUNTER_SEED, scope.as_ref(), wallet.as_ref()], &crate::ID)
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub struct MintRule {
    pub mint: SpecAddress,
    pub window_seconds: PodU32,
    pub mode: MintModeCode,
    pub reserved: [u8; 3],
    pub limit: PodU64,
}

impl MintRule {
    pub const AMOUNT: MintModeCode = MintModeCode::new(MintMode::Amount);
    pub const PERCENT: MintModeCode = MintModeCode::new(MintMode::Percent);

    pub fn validates(&self) -> bool {
        self.reserved == [0; 3]
            && self.window_seconds.get() > 0
            && match self.mode.get() {
                Ok(MintMode::Amount) => true,
                Ok(MintMode::Percent) => self.limit.get() <= 10_000,
                Err(_) => false,
            }
    }

    pub fn maximum(&self, before: u128) -> Result<u128> {
        let limit = u128::from(self.limit.get());
        match self.mode.get()? {
            MintMode::Amount => Ok(limit),
            MintMode::Percent => before
                .checked_mul(limit)
                .and_then(|value| value.checked_div(10_000))
                .ok_or(ProgramError::ArithmeticOverflow),
        }
    }

    pub fn no_wider_than(&self, old: &Self) -> bool {
        self.mint == old.mint
            && self.mode == old.mode
            && self.window_seconds.get() >= old.window_seconds.get()
            && self.limit.get() <= old.limit.get()
    }
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub struct TimingRule {
    pub interface: [u8; 32],
    pub delay: PodU32,
    pub cooldown: PodU32,
}

impl TimingRule {
    pub fn no_wider_than(&self, old: &Self) -> bool {
        self.interface == old.interface
            && self.delay.get() >= old.delay.get()
            && self.cooldown.get() >= old.cooldown.get()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ConfigV1 {
    pub version: u8,
    pub mint_count: u8,
    pub timing_count: u8,
    pub reserved: [u8; 5],
    pub scope: SpecAddress,
    pub mints: [MintRule; MAX_MINTS],
    pub timings: [TimingRule; MAX_TIMINGS],
}

impl ConfigV1 {
    pub fn parse(bytes: &[u8]) -> Result<&Self> {
        let config: &Self = bytemuck::try_from_bytes(bytes).map_err(|_| ProgramError::InvalidAccountData)?;
        require!(config.version == VERSION && config.reserved == [0; 5], ProgramError::InvalidAccountData);

        Ok(config)
    }

    pub fn mints(&self) -> Result<&[MintRule]> {
        self.mints.get(..usize::from(self.mint_count)).ok_or(ProgramError::InvalidAccountData)
    }

    pub fn timings(&self) -> Result<&[TimingRule]> {
        self.timings.get(..usize::from(self.timing_count)).ok_or(ProgramError::InvalidAccountData)
    }

    pub fn timing(&self, key: &[u8; 32]) -> Result<Option<&TimingRule>> {
        Ok(self.timings()?.iter().find(|timing| &timing.interface == key))
    }

    pub fn mint_rule(&self, mint: &SpecAddress) -> Result<Option<&MintRule>> {
        Ok(self.mints()?.iter().find(|rule| &rule.mint == mint))
    }

    pub fn validate(&self) -> Result<()> {
        let (mints, vacant) =
            self.mints.split_at_checked(usize::from(self.mint_count)).ok_or(ProgramError::InvalidAccountData)?;
        require!(
            vacant.iter().all(|rule| *rule == MintRule::zeroed())
                && mints.iter().all(MintRule::validates)
                && mints.windows(2).all(|pair| matches!(pair, [left, right] if left.mint.0 < right.mint.0)),
            ProgramError::InvalidAccountData
        );

        let (timings, vacant) =
            self.timings.split_at_checked(usize::from(self.timing_count)).ok_or(ProgramError::InvalidAccountData)?;
        require!(
            vacant.iter().all(|rule| *rule == TimingRule::zeroed())
                && timings.iter().all(|rule| rule.interface != [0; 32])
                && timings.windows(2).all(|pair| matches!(pair, [left, right] if left.interface < right.interface)),
            ProgramError::InvalidAccountData
        );

        Ok(())
    }

    pub fn no_wider_than(&self, old: &Self) -> Result<bool> {
        let mints = self.mints()?;
        let timing = self.timings()?;
        Ok(mints
            .iter()
            .all(|new| old.mint_rule(&new.mint).is_ok_and(|prior| prior.is_some_and(|prior| new.no_wider_than(prior))))
            && old.timings()?.iter().all(|prior| timing.iter().any(|new| new.no_wider_than(prior))))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Holding {
    pub mint: SpecAddress,
    pub lamports: PodU64,
    pub tokens: PodU64,
    pub delegate: SpecAddress,
    pub allowance: PodU64,
    pub token_kind: TokenKindCode,
    pub closes: CloseAuthorityCode,
    pub reserved: [u8; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Debt {
    pub mint: SpecAddress,
    pub at: PodU64,
    pub amount: PodU64,
    pub present: u8,
    pub reserved: [u8; 7],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Stamp {
    pub key: [u8; 32],
    pub at: PodU64,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Scheduled {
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
pub(crate) struct CounterV1 {
    pub version: u8,
    pub active: u8,
    pub count: u8,
    pub reserved: [u8; 5],
    pub scope: SpecAddress,
    pub wallet: SpecAddress,
    pub scratch: SpecAddress,
    pub slot: PodU64,
    pub config: ConfigV1,
    pub holdings: [Holding; MAX_TRACKED],
    pub debts: [Debt; MAX_MINTS],
    pub cooldowns: [Stamp; MAX_TIMINGS],
    pub scheduled: [Scheduled; MAX_SCHEDULED],
}

impl CounterV1 {
    pub fn parse_mut(bytes: &mut [u8]) -> Result<&mut Self> {
        let (tag, bytes) = bytes.split_at_mut_checked(8).ok_or(ProgramError::InvalidAccountData)?;
        require!(tag == COUNTER_TAG, ProgramError::InvalidAccountData);
        let counter: &mut Self = bytemuck::try_from_bytes_mut(bytes).map_err(|_| ProgramError::InvalidAccountData)?;
        require!(
            counter.version == VERSION && counter.active <= 1 && counter.reserved == [0; 5],
            ProgramError::InvalidAccountData
        );

        Ok(counter)
    }

    pub fn schedule(&mut self, key: [u8; 32], now: u64, window_seconds: u32) -> Result<()> {
        let live = self.scheduled.iter().any(|entry| entry.key == key && !entry.is_expired(now));
        require!(!live, ProgramError::AccountAlreadyInitialized);

        let expires = now.checked_add(u64::from(window_seconds)).ok_or(ProgramError::ArithmeticOverflow)?;
        let index = self
            .scheduled
            .iter()
            .position(|entry| entry.key == key)
            .or_else(|| self.scheduled.iter().position(|entry| entry.is_expired(now)))
            .ok_or(ProgramError::AccountDataTooSmall)?;
        let slot = self.scheduled.get_mut(index).ok_or(ProgramError::AccountDataTooSmall)?;
        *slot = Scheduled { key, at: PodU64::new(now), expires: PodU64::new(expires) };

        Ok(())
    }

    pub fn cancel(&mut self, key: &[u8; 32]) -> Result<()> {
        let slot = self.scheduled.iter_mut().find(|entry| &entry.key == key).ok_or(ProgramError::InvalidArgument)?;
        *slot = Scheduled::zeroed();

        Ok(())
    }
}

pub const CONFIG_LEN: usize = 8 + core::mem::size_of::<ConfigV1>();
pub const COUNTER_LEN: usize = 8 + core::mem::size_of::<CounterV1>();

const _: () = {
    assert!(core::mem::size_of::<MintRule>() == 48);
    assert!(core::mem::size_of::<TimingRule>() == 40);
    assert!(core::mem::size_of::<ConfigV1>() == 744);
    assert!(core::mem::size_of::<Holding>() == 96);
    assert!(core::mem::size_of::<Debt>() == 56);
    assert!(core::mem::size_of::<Stamp>() == 40);
    assert!(core::mem::size_of::<Scheduled>() == 48);
    assert!(core::mem::size_of::<CounterV1>() == 8_152);
    assert!(COUNTER_LEN <= 10_240);
    assert!(MAX_SCHEDULE_WINDOW_SECONDS > 0);
    assert!(core::mem::align_of::<ConfigV1>() == 1);
    assert!(core::mem::align_of::<CounterV1>() == 1);
};
