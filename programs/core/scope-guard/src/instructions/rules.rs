//! The rule sets that a configure step writes: a whole set, or the stored set with one rule set or
//! removed. Each set is sorted by key, so the config's checks see the one order that they accept.

use alloc::vec::Vec;

use anchor_lang::prelude::*;
use intents_accounts::ProgramHasher;
use intents_spec::registry::guard::{
    GuardConfig, MintMode, MintRuleV1, TimingRuleV1, Unlisted, DEFENCE_INTERFACE_NAMES,
};
use intents_spec::registry::{scope_rule, ORGANIZATION_SEED};
use intents_spec::wire::{Checked, PodU32, PodU64, Reserved};
use intents_spec::Address as SpecAddress;
use intents_spec::NameHasher;

use crate::error::GuardError;
use crate::state::REGISTRY;

#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone, Copy)]
pub struct MintRuleArgs {
    pub mint: Address,
    pub window_seconds: u32,
    pub mode: u8,
    pub limit: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone, Copy)]
pub struct TimingRuleArgs {
    /// The scope key of the interface at its major version.
    pub interface: [u8; 32],
    pub delay: u32,
    pub cooldown: u32,
}

/// An interface at a major version, by the name of its organization and its own name. The guard
/// derives the organization's registry account from the name and hashes the three to the key that
/// the registry gives the interface's scope rule. A signed message then names the interface, and no
/// address can name a publisher that is not an organization's account.
#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone)]
pub struct InterfaceRef {
    pub organization: String,
    pub name: String,
    pub major: u16,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType, Clone)]
pub struct InterfaceTimingArgs {
    pub interface: InterfaceRef,
    pub delay: u32,
    pub cooldown: u32,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ConfigureArgs {
    pub unlisted: u8,
    pub mints: Vec<MintRuleArgs>,
    pub timings: Vec<TimingRuleArgs>,
}

/// The rules that a config will hold.
pub struct RuleSet {
    pub unlisted: Unlisted,
    pub mints: Vec<MintRuleV1>,
    pub timings: Vec<TimingRuleV1>,
}

impl ConfigureArgs {
    /// The arguments that configure exactly these rules.
    pub fn of(unlisted: Unlisted, mints: &[MintRuleV1], timings: &[TimingRuleV1]) -> Self {
        Self {
            unlisted: unlisted.code(),
            mints: mints.iter().map(MintRuleArgs::of).collect(),
            timings: timings.iter().map(TimingRuleArgs::of).collect(),
        }
    }
}

impl MintRuleArgs {
    pub fn of(rule: &MintRuleV1) -> Self {
        Self {
            mint: Address::new_from_array(rule.mint.0),
            window_seconds: rule.window_seconds.get(),
            mode: rule.mode.get().map_or(0, MintMode::code),
            limit: rule.limit.get(),
        }
    }

    fn rule(&self) -> Result<MintRuleV1> {
        Ok(MintRuleV1 {
            mint: SpecAddress(self.mint.to_bytes()),
            window_seconds: PodU32::new(self.window_seconds),
            mode: Checked::new(MintMode::try_from(self.mode).map_err(|_| GuardError::BadConfig)?),
            reserved: Reserved::ZERO,
            limit: PodU64::new(self.limit),
        })
    }
}

impl TimingRuleArgs {
    pub fn of(rule: &TimingRuleV1) -> Self {
        Self { interface: rule.interface, delay: rule.delay.get(), cooldown: rule.cooldown.get() }
    }

    fn rule(&self) -> TimingRuleV1 {
        TimingRuleV1 {
            delay: PodU32::new(self.delay),
            cooldown: PodU32::new(self.cooldown),
            ..TimingRuleV1::none(self.interface)
        }
    }
}

impl InterfaceRef {
    pub fn key(&self) -> [u8; 32] {
        let organization_hash = ProgramHasher::sha256(&[self.organization.as_bytes()]);
        let seeds: [&[u8]; 2] = [ORGANIZATION_SEED, &organization_hash];
        let publisher = Address::find_program_address(&seeds, &REGISTRY).0;
        let name_hash = ProgramHasher::sha256(&[self.name.as_bytes()]);

        scope_rule::interface_key::<ProgramHasher>(&SpecAddress(publisher.to_bytes()), &name_hash, self.major)
    }
}

impl InterfaceTimingArgs {
    /// The rule of the interface. A solana.org interface that only cancels or tightens takes no timing
    /// at any major, so a new major of one cannot slow the owner's defence.
    pub fn rule(&self) -> Result<TimingRuleArgs> {
        let defends = self.interface.organization == "solana.org"
            && DEFENCE_INTERFACE_NAMES.contains(&self.interface.name.as_str());
        require!(!defends || (self.delay == 0 && self.cooldown == 0), GuardError::TimedDefence);

        Ok(TimingRuleArgs { interface: self.interface.key(), delay: self.delay, cooldown: self.cooldown })
    }
}

/// The `stored` rules, with room for the one rule that a single-rule step may add.
fn with_room_for_one<T: Copy>(stored: &[T]) -> Vec<T> {
    let mut rules = Vec::with_capacity(stored.len().saturating_add(1));
    rules.extend_from_slice(stored);

    rules
}

pub fn unlisted(code: u8) -> Result<Unlisted> {
    Unlisted::try_from(code).map_err(|_| GuardError::BadConfig.into())
}

impl RuleSet {
    /// The rules of a config that limits nothing, which a first single-rule step starts from.
    pub fn none() -> Self {
        Self { unlisted: Unlisted::Unlimited, mints: Vec::new(), timings: Vec::new() }
    }

    pub fn of(args: &ConfigureArgs) -> Result<Self> {
        let mut mints = args.mints.iter().map(MintRuleArgs::rule).collect::<Result<Vec<_>>>()?;
        let mut timings: Vec<TimingRuleV1> = args.timings.iter().map(TimingRuleArgs::rule).collect();
        mints.sort_unstable_by_key(|rule| rule.mint.0);
        timings.sort_unstable_by_key(|rule| rule.interface);

        Ok(Self { unlisted: unlisted(args.unlisted)?, mints, timings })
    }

    pub fn stored(config: &GuardConfig<'_>) -> Result<Self> {
        let error = |_| GuardError::BadConfig;

        Ok(Self {
            unlisted: config.unlisted().map_err(error)?,
            mints: with_room_for_one(config.mints().map_err(error)?),
            timings: with_room_for_one(config.timings().map_err(error)?),
        })
    }

    pub fn set_mint(&mut self, args: &MintRuleArgs) -> Result<()> {
        let rule = args.rule()?;
        match self.mints.binary_search_by_key(&rule.mint.0, |held| held.mint.0) {
            Ok(at) => *self.mints.get_mut(at).ok_or(GuardError::BadConfig)? = rule,
            Err(at) => self.mints.insert(at, rule),
        }

        Ok(())
    }

    pub fn remove_mint(&mut self, mint: &Address) -> Result<()> {
        let at = self.mints.binary_search_by_key(&mint.to_bytes(), |held| held.mint.0);
        self.mints.remove(at.map_err(|_| GuardError::NoRule)?);

        Ok(())
    }

    pub fn set_timing(&mut self, args: &TimingRuleArgs) {
        let rule = args.rule();
        match self.timings.binary_search_by_key(&rule.interface, |held| held.interface) {
            Ok(at) => {
                if let Some(held) = self.timings.get_mut(at) {
                    *held = rule;
                }
            }
            Err(at) => self.timings.insert(at, rule),
        }
    }

    pub fn remove_timing(&mut self, interface: &[u8; 32]) -> Result<()> {
        let at = self.timings.binary_search_by_key(interface, |held| held.interface);
        self.timings.remove(at.map_err(|_| GuardError::NoRule)?);

        Ok(())
    }

    /// These rules as a write at `now` stores them over `stored`. Each timing carries the start of
    /// its delay forward, or starts it at `now` when the delay rises.
    pub fn stamped(self, stored: &[TimingRuleV1], now: u64) -> Self {
        let held = |interface: &[u8; 32]| {
            stored.binary_search_by_key(interface, |rule| rule.interface).ok().and_then(|at| stored.get(at))
        };
        let timings = self.timings.into_iter().map(|rule| rule.stamped(held(&rule.interface), now)).collect();

        Self { timings, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mint(byte: u8, limit: u64) -> MintRuleArgs {
        MintRuleArgs { mint: Address::new_from_array([byte; 32]), window_seconds: 60, mode: 1, limit }
    }

    #[test]
    fn a_single_rule_step_keeps_the_rules_sorted_and_replaces_its_own_rule() {
        let mut rules = RuleSet::none();
        rules.set_mint(&mint(5, 1)).unwrap();
        rules.set_mint(&mint(2, 1)).unwrap();
        rules.set_mint(&mint(5, 9)).unwrap();

        assert_eq!(
            rules.mints.iter().map(|rule| (rule.mint.0[0], rule.limit.get())).collect::<Vec<_>>(),
            [(2, 1), (5, 9)]
        );
        rules.remove_mint(&Address::new_from_array([2; 32])).unwrap();
        assert_eq!(rules.mints.len(), 1);
        assert!(rules.remove_mint(&Address::new_from_array([2; 32])).is_err());
        assert!(rules.set_mint(&MintRuleArgs { mode: 9, ..mint(1, 1) }).is_err());
    }

    #[test]
    fn a_timing_step_keeps_the_timings_sorted() {
        let mut rules = RuleSet::none();
        for interface in [7, 3, 7] {
            rules.set_timing(&TimingRuleArgs { interface: [interface; 32], delay: 60, cooldown: 0 });
        }

        assert_eq!(rules.timings.iter().map(|rule| rule.interface[0]).collect::<Vec<_>>(), [3, 7]);
        assert!(rules.remove_timing(&[9; 32]).is_err());
    }

    #[test]
    fn a_write_starts_only_a_raised_delay() {
        let timing = |interface: u8, delay: u32| TimingRuleArgs { interface: [interface; 32], delay, cooldown: 0 };
        let mut first = RuleSet::none();
        first.set_timing(&timing(1, 60));
        first.set_timing(&timing(2, 60));
        let stored = first.stamped(&[], 100).timings;

        let mut next = RuleSet { unlisted: Unlisted::Unlimited, mints: Vec::new(), timings: stored.clone() };
        next.set_timing(&timing(1, 90));
        next.set_timing(&timing(3, 0));
        let starts: Vec<u64> = next.stamped(&stored, 500).timings.iter().map(|rule| rule.delay_since.get()).collect();

        assert_eq!(starts, [500, 100, 0]);
    }
}
