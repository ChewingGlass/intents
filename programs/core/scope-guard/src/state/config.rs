//! The guard's rules for one scope: spending limits for each mint, and the delay and cooldown of
//! each interface.

use anchor_lang::prelude::*;
use bytemuck::{Pod, Zeroable};
use intents_spec::wire::{Checked, PodU32, PodU64};
use intents_spec::Address as SpecAddress;

use super::{Versioned, MAX_MINTS, MAX_TIMINGS, VERSION};
use crate::code::MintMode;
use crate::error::GuardError;

pub const CONFIG_LEN: usize = core::mem::size_of::<ConfigV1>();

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub struct MintRule {
    pub mint: SpecAddress,
    pub window_seconds: PodU32,
    pub mode: Checked<MintMode, 1>,
    pub reserved: [u8; 3],
    pub limit: PodU64,
}

impl MintRule {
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
        match self.mode.get().map_err(|_| GuardError::BadConfig)? {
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

#[account]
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
        let config: &Self = bytemuck::try_from_bytes(bytes).map_err(|_| GuardError::BadConfig)?;
        require!(config.is_valid(), GuardError::BadConfig);

        Ok(config)
    }

    pub fn mints(&self) -> Result<&[MintRule]> {
        self.mints.get(..usize::from(self.mint_count)).ok_or(GuardError::BadConfig.into())
    }

    pub fn timings(&self) -> Result<&[TimingRule]> {
        self.timings.get(..usize::from(self.timing_count)).ok_or(GuardError::BadConfig.into())
    }

    pub fn timing(&self, key: &[u8; 32]) -> Result<Option<&TimingRule>> {
        Ok(self.timings()?.iter().find(|timing| &timing.interface == key))
    }

    pub fn mint_rule(&self, mint: &SpecAddress) -> Result<Option<&MintRule>> {
        Ok(self.mints()?.iter().find(|rule| &rule.mint == mint))
    }

    pub fn validate(&self) -> Result<()> {
        let (mints, vacant) = self.mints.split_at_checked(usize::from(self.mint_count)).ok_or(GuardError::BadConfig)?;
        require!(
            vacant.iter().all(|rule| *rule == MintRule::zeroed())
                && mints.iter().all(MintRule::validates)
                && mints.windows(2).all(|pair| matches!(pair, [left, right] if left.mint.0 < right.mint.0)),
            GuardError::BadConfig
        );

        let (timings, vacant) =
            self.timings.split_at_checked(usize::from(self.timing_count)).ok_or(GuardError::BadConfig)?;
        require!(
            vacant.iter().all(|rule| *rule == TimingRule::zeroed())
                && timings.iter().all(|rule| rule.interface != [0; 32])
                && timings.windows(2).all(|pair| matches!(pair, [left, right] if left.interface < right.interface)),
            GuardError::BadConfig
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

impl Versioned for ConfigV1 {
    fn is_valid(&self) -> bool {
        self.version == VERSION && self.reserved == [0; 5]
    }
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

#[cfg(test)]
mod tests {
    use anchor_lang::Discriminator;
    use bytemuck::bytes_of;

    use super::*;
    use crate::code::MintMode;

    /// The wallet page reads the config account by offsets. A change of this layout fails here until
    /// `fixtures/accounts/scope-guard-config.hex` is recorded again with
    /// `RECORD_ACCOUNT_FIXTURES=1 cargo test -p scope-guard --lib`, and then fails in the wallet until
    /// its offsets follow.
    #[test]
    fn the_config_account_matches_the_recorded_bytes() {
        let mut config = ConfigV1::zeroed();
        config.version = VERSION;
        config.mint_count = 2;
        config.timing_count = 1;
        config.scope = SpecAddress([1; 32]);
        config.mints = [
            MintRule {
                mint: SpecAddress([2; 32]),
                window_seconds: PodU32::new(3600),
                mode: Checked::new(MintMode::Amount),
                reserved: [0; 3],
                limit: PodU64::new(1_500_000_000),
            },
            MintRule {
                mint: SpecAddress([3; 32]),
                window_seconds: PodU32::new(86_400),
                mode: Checked::new(MintMode::Percent),
                reserved: [0; 3],
                limit: PodU64::new(2_500),
            },
            MintRule::zeroed(),
            MintRule::zeroed(),
            MintRule::zeroed(),
            MintRule::zeroed(),
            MintRule::zeroed(),
            MintRule::zeroed(),
        ];
        config.timings[0] = TimingRule { interface: [4; 32], delay: PodU32::new(60), cooldown: PodU32::new(30) };
        assert!(config.validate().is_ok());

        let bytes = [ConfigV1::DISCRIMINATOR, bytes_of(&config)].concat();
        assert_eq!(bytes.len(), 752);
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/accounts/scope-guard-config.hex");

        if std::env::var_os("RECORD_ACCOUNT_FIXTURES").is_some() {
            std::fs::write(&path, format!("{hex}\n")).unwrap();
        }

        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), hex);
    }
}
