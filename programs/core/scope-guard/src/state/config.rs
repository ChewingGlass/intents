//! The guard's rules for one scope: spending limits for each mint, and the delay and cooldown of
//! each interface.

use anchor_lang::prelude::*;
use bytemuck::{Pod, Zeroable};
use intents_spec::wire::{PodU32, PodU64};
use intents_spec::Address as SpecAddress;

use super::{MAX_MINTS, MAX_TIMINGS, VERSION};
use crate::code::{MintMode, MintModeCode};

pub const CONFIG_TAG: &[u8; 8] = b"GrdCfgV1";
pub const CONFIG_LEN: usize = 8 + core::mem::size_of::<ConfigV1>();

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
    pub fn scope_address(&self) -> Address {
        Address::new_from_array(self.scope.0)
    }

    pub fn parse(bytes: &[u8]) -> Result<&Self> {
        let config: &Self = bytemuck::try_from_bytes(bytes).map_err(|_| ProgramError::InvalidAccountData)?;
        require!(config.is_valid(), ProgramError::InvalidAccountData);

        Ok(config)
    }

    /// Whether this version wrote the config.
    pub fn is_valid(&self) -> bool {
        self.version == VERSION && self.reserved == [0; 5]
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

impl Owner for ConfigV1 {
    const OWNER: Address = crate::ID;
}

impl Discriminator for ConfigV1 {
    const DISCRIMINATOR: &'static [u8] = CONFIG_TAG;
}

const _: () = {
    assert!(core::mem::size_of::<MintRule>() == 48);
    assert!(core::mem::size_of::<TimingRule>() == 40);
    assert!(core::mem::size_of::<ConfigV1>() == 744);
    assert!(core::mem::align_of::<ConfigV1>() == 1);
    assert!(core::mem::offset_of!(ConfigV1, scope) == 8);
    assert!(core::mem::offset_of!(ConfigV1, mints) == 40);
    assert!(core::mem::offset_of!(ConfigV1, timings) == 424);
};
