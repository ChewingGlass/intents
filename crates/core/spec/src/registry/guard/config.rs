//! The guard's rules for one scope: a spending limit for each listed mint, what an unlisted mint
//! may lose, and the delay and cooldown of each listed interface. The rules are sorted by key, so a
//! hook finds one with a binary search, and a config with few rules costs little to read.

use bytemuck::{Pod, Zeroable};

use super::codes::{MintMode, Unlisted};
use crate::limits::{GUARD_MINT_RULES, GUARD_TIMING_RULES};
use crate::values::mint::NATIVE_MINT;
use crate::wire::document::{CheckedPart, DocumentView};
use crate::wire::{Checked, DocumentHeaderV1, PodU32, PodU64, Reserved};
use crate::{document, Address, Entry, SpecError, Table};

/// The value of `ConfigV1.version` before the config became a document. A document's header holds
/// the spec version instead, and this byte names the guard's own version.
pub const GUARD_CONFIG_VERSION: u8 = 2;

/// The most that a mint may lose in a window that decays linearly. `Percent` counts basis points of
/// the holdings at the start of the call.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct MintRuleV1 {
    pub mint: Address,
    pub window_seconds: PodU32,
    pub mode: Checked<MintMode, 1>,
    pub reserved: Reserved<3>,
    pub limit: PodU64,
}

/// The delay before an intent of an interface runs, counted from its schedule, and the shortest
/// time between two runs. `interface` is the scope key of the interface at its major version.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct TimingRuleV1 {
    pub interface: [u8; 32],
    pub delay: PodU32,
    pub cooldown: PodU32,
}

const BASIS_POINTS: u64 = 10_000;

impl MintRuleV1 {
    pub fn validates(&self) -> bool {
        self.reserved.is_zero()
            && self.window_seconds.get() > 0
            && match self.mode.get() {
                Ok(MintMode::Amount) => true,
                Ok(MintMode::Percent) => self.limit.get() <= BASIS_POINTS,
                Err(_) => false,
            }
    }

    /// The most that may leave in a window, from `before`, the holdings at the start of the call.
    pub fn maximum(&self, before: u128) -> Result<u128, SpecError> {
        let limit = u128::from(self.limit.get());
        match self.mode.get()? {
            MintMode::Amount => Ok(limit),
            MintMode::Percent => before
                .checked_mul(limit)
                .and_then(|value| value.checked_div(u128::from(BASIS_POINTS)))
                .ok_or(SpecError::OutOfBounds),
        }
    }

    pub fn no_wider_than(&self, old: &Self) -> bool {
        self.mint == old.mint
            && self.mode == old.mode
            && self.window_seconds.get() >= old.window_seconds.get()
            && self.limit.get() <= old.limit.get()
    }
}

impl TimingRuleV1 {
    /// The rule of an interface that no rule names: no delay and no cooldown.
    pub fn none(interface: [u8; 32]) -> Self {
        Self { interface, delay: PodU32::new(0), cooldown: PodU32::new(0) }
    }

    pub fn no_wider_than(&self, old: &Self) -> bool {
        self.delay.get() >= old.delay.get() && self.cooldown.get() >= old.cooldown.get()
    }
}

/// What a config permits a mint to lose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap<'c> {
    Nothing,
    Rule(&'c MintRuleV1),
    Unlimited,
}

impl Cap<'_> {
    /// Whether this cap permits no more than `old` in any window.
    pub fn no_wider_than(&self, old: &Cap<'_>) -> bool {
        match (self, old) {
            (Cap::Nothing, _) | (_, Cap::Unlimited) => true,
            (Cap::Rule(new), Cap::Rule(old)) => new.no_wider_than(old),
            (Cap::Rule(_) | Cap::Unlimited, Cap::Nothing) | (Cap::Unlimited, Cap::Rule(_)) => false,
        }
    }
}

/// The rules of the guard of one scope.
#[document(kind = GuardConfig, stored)]
pub struct GuardConfigDoc {
    pub header: DocumentHeaderV1,
    pub version: u8,
    pub unlisted: Checked<Unlisted, 1>,
    pub scope: Address,
    /// Counts each change of the rules. A counter records it at the before hook, so the after hook
    /// charges a call against the rules that the call started with.
    pub generation: PodU64,
    /// Sorted by mint, each mint once.
    #[table(max = GUARD_MINT_RULES, held)]
    pub mints: Table<MintRuleV1>,
    /// Sorted by interface, each interface once.
    #[table(max = GUARD_TIMING_RULES)]
    pub timings: Table<TimingRuleV1>,
    pub reserved: Reserved<4>,
}

/// A guard config, borrowed from its bytes.
pub type GuardConfig<'a> = DocumentView<'a, GuardConfigDoc>;

impl CheckedPart for GuardConfigDoc {
    /// A config that refuses unlisted mints holds a rule for SOL, because each call pays its relay
    /// fee and its rent in SOL. Without one, no call could run, the removal of the guard included.
    fn validate(config: &GuardConfig<'_>) -> Result<(), SpecError> {
        config.check_layout()?;
        config.check_limits().map_err(|_| SpecError::TooLarge)?;
        let mints = config.mints()?;
        let timings = config.timings()?;
        let sorted_mints = mints.windows(2).all(|pair| matches!(pair, [left, right] if left.mint.0 < right.mint.0));
        let sorted_timings =
            timings.windows(2).all(|pair| matches!(pair, [left, right] if left.interface < right.interface));
        let pays_fees = config.unlisted()? == Unlisted::Unlimited || config.listed(&NATIVE_MINT)?.is_some();
        let valid = config.fixed().version == GUARD_CONFIG_VERSION
            && sorted_mints
            && sorted_timings
            && pays_fees
            && mints.iter().all(MintRuleV1::validates)
            && timings.iter().all(|timing| timing.interface != [0; 32]);

        match valid {
            true => Ok(()),
            false => Err(SpecError::NotCanonical),
        }
    }
}

impl<'a> GuardConfig<'a> {
    pub fn scope(&self) -> &'a Address {
        &self.fixed().scope
    }

    pub fn generation(&self) -> u64 {
        self.fixed().generation.get()
    }

    pub fn unlisted(&self) -> Result<Unlisted, SpecError> {
        self.fixed().unlisted.get()
    }

    /// The rule of `mint`, or `None` when no rule names it.
    #[inline]
    pub fn listed(&self, mint: &Address) -> Result<Option<&'a MintRuleV1>, SpecError> {
        let mints = self.mints()?;

        Ok(mints.binary_search_by(|rule| rule.mint.0.cmp(&mint.0)).ok().and_then(|at| mints.get(at)))
    }

    /// What `mint` may lose.
    #[inline]
    pub fn cap(&self, mint: &Address) -> Result<Cap<'a>, SpecError> {
        match (self.listed(mint)?, self.unlisted()?) {
            (Some(rule), _) => Ok(Cap::Rule(rule)),
            (None, Unlisted::Refuse) => Ok(Cap::Nothing),
            (None, Unlisted::Unlimited) => Ok(Cap::Unlimited),
        }
    }

    /// The timing of the interface with scope key `key`, or `None`.
    #[inline]
    pub fn timing(&self, key: &[u8; 32]) -> Result<Option<&'a TimingRuleV1>, SpecError> {
        let timings = self.timings()?;

        Ok(timings.binary_search_by(|rule| rule.interface.cmp(key)).ok().and_then(|at| timings.get(at)))
    }

    /// Whether this config permits no more than `old`: no mint may lose more, no interface waits
    /// less, and an unlisted mint may lose no more.
    pub fn no_wider_than(&self, old: &GuardConfig<'_>) -> Result<bool, SpecError> {
        let unlisted = self.unlisted()?.code() <= old.unlisted()?.code();
        let mints = self.mints()?.iter().chain(old.mints()?).try_fold(true, |narrower, rule| {
            Ok::<_, SpecError>(narrower && self.cap(&rule.mint)?.no_wider_than(&old.cap(&rule.mint)?))
        })?;
        let timing_of = |config: &GuardConfig<'_>, key: &[u8; 32]| {
            config.timing(key).map(|found| found.copied().unwrap_or(TimingRuleV1::none(*key)))
        };
        let timings = self.timings()?.iter().chain(old.timings()?).try_fold(true, |narrower, rule| {
            Ok::<_, SpecError>(
                narrower && timing_of(self, &rule.interface)?.no_wider_than(&timing_of(old, &rule.interface)?),
            )
        })?;

        Ok(unlisted && mints && timings)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::*;
    use crate::wire::{describe, Builder};

    const SNAPSHOT: &str = include_str!("config_layout.txt");
    const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/registry/guard/config_layout.txt");

    pub(crate) fn rule(mint: u8, limit: u64) -> MintRuleV1 {
        MintRuleV1 {
            mint: Address([mint; 32]),
            window_seconds: PodU32::new(60),
            mode: Checked::new(MintMode::Amount),
            reserved: Reserved::ZERO,
            limit: PodU64::new(limit),
        }
    }

    pub(crate) fn timing(interface: u8, delay: u32) -> TimingRuleV1 {
        TimingRuleV1 { interface: [interface; 32], delay: PodU32::new(delay), cooldown: PodU32::new(0) }
    }

    pub(crate) fn config(unlisted: Unlisted, mints: &[MintRuleV1], timings: &[TimingRuleV1]) -> Vec<u8> {
        Builder::<GuardConfigDoc> {
            version: GUARD_CONFIG_VERSION,
            unlisted: Checked::new(unlisted),
            scope: Address([7; 32]),
            generation: PodU64::new(0),
            mints,
            timings,
            pool: &[],
        }
        .build()
        .unwrap()
    }

    #[test]
    fn a_config_holds_its_rules_sorted_and_refuses_a_lock_without_sol() {
        let sol = rule(0, 10);
        let parsed = |bytes: &[u8]| GuardConfig::parse(bytes).map(|_| ());

        assert_eq!(parsed(&config(Unlisted::Refuse, &[sol, rule(3, 5)], &[timing(1, 9)])), Ok(()));
        assert!(parsed(&config(Unlisted::Refuse, &[rule(3, 5), sol], &[])).is_err());
        assert!(parsed(&config(Unlisted::Refuse, &[sol, sol], &[])).is_err());
        assert!(parsed(&config(Unlisted::Refuse, &[rule(3, 5)], &[])).is_err());
        assert_eq!(parsed(&config(Unlisted::Unlimited, &[rule(3, 5)], &[])), Ok(()));
        assert!(parsed(&config(Unlisted::Unlimited, &[], &[timing(2, 1), timing(1, 1)])).is_err());
    }

    #[test]
    fn a_config_finds_each_cap_and_timing() {
        let bytes = config(Unlisted::Refuse, &[rule(0, 10), rule(3, 5)], &[timing(1, 9)]);
        let parsed = GuardConfig::parse(&bytes).unwrap();

        assert_eq!(parsed.cap(&Address([3; 32])), Ok(Cap::Rule(&rule(3, 5))));
        assert_eq!(parsed.cap(&Address([4; 32])), Ok(Cap::Nothing));
        assert_eq!(parsed.timing(&[1; 32]), Ok(Some(&timing(1, 9))));
        assert_eq!(parsed.timing(&[2; 32]), Ok(None));
    }

    #[test]
    fn a_narrower_config_caps_no_mint_higher_and_delays_no_interface_less() {
        let old_bytes = config(Unlisted::Refuse, &[rule(0, 10), rule(3, 5)], &[timing(1, 9)]);
        let old = GuardConfig::parse(&old_bytes).unwrap();
        let narrower = |unlisted, mints: &[MintRuleV1], timings: &[TimingRuleV1]| {
            let bytes = config(unlisted, mints, timings);
            GuardConfig::parse(&bytes).unwrap().no_wider_than(&old).unwrap()
        };

        assert!(narrower(Unlisted::Refuse, &[rule(0, 10)], &[timing(1, 9), timing(2, 1)]));
        assert!(narrower(Unlisted::Refuse, &[rule(0, 9), rule(3, 5)], &[timing(1, 10)]));
        assert!(!narrower(Unlisted::Refuse, &[rule(0, 11), rule(3, 5)], &[timing(1, 9)]));
        assert!(!narrower(Unlisted::Refuse, &[rule(0, 10), rule(3, 5), rule(4, 1)], &[timing(1, 9)]));
        assert!(!narrower(Unlisted::Refuse, &[rule(0, 10), rule(3, 5)], &[]));
        assert!(!narrower(Unlisted::Unlimited, &[rule(0, 10), rule(3, 5)], &[timing(1, 9)]));
    }

    #[test]
    fn under_unlimited_unlisted_mints_a_removed_rule_widens() {
        let old_bytes = config(Unlisted::Unlimited, &[rule(3, 5)], &[]);
        let old = GuardConfig::parse(&old_bytes).unwrap();
        let removed = config(Unlisted::Unlimited, &[], &[]);
        let added = config(Unlisted::Unlimited, &[rule(3, 5), rule(4, 1)], &[]);
        let refusing = config(Unlisted::Refuse, &[rule(0, 1)], &[]);

        assert!(!GuardConfig::parse(&removed).unwrap().no_wider_than(&old).unwrap());
        assert!(GuardConfig::parse(&added).unwrap().no_wider_than(&old).unwrap());
        assert!(GuardConfig::parse(&refusing).unwrap().no_wider_than(&old).unwrap());
    }

    #[test]
    fn the_layout_matches_its_snapshot() {
        assert_eq!(
            describe(GuardConfigDoc::LAYOUT),
            SNAPSHOT,
            "after a deliberate change, run `cargo test -p intents-spec -- --ignored bless`"
        );
    }

    #[test]
    #[ignore = "writes the layout snapshot"]
    fn bless_the_layout_snapshot() {
        std::fs::write(SNAPSHOT_PATH, describe(GuardConfigDoc::LAYOUT)).unwrap();
    }

    proptest::proptest! {
        #[test]
        fn parsing_never_panics(bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..1024)) {
            let _ = GuardConfig::parse(&bytes);
            let _ = GuardConfig::parse_stored(&bytes).map(|config| (config.mints(), config.timings()));
            let _ = super::super::GuardCounter::parse(&bytes);
        }

        #[test]
        fn a_valid_config_round_trips(
            limits in proptest::collection::btree_map(proptest::prelude::any::<u8>(), 1..u64::MAX, 0..GUARD_MINT_RULES),
            delays in proptest::collection::btree_map(1..=u8::MAX, proptest::prelude::any::<u32>(), 0..GUARD_TIMING_RULES),
        ) {
            let mints: Vec<MintRuleV1> = limits.iter().map(|(mint, limit)| rule(*mint, *limit)).collect();
            let timings: Vec<TimingRuleV1> = delays.iter().map(|(interface, delay)| timing(*interface, *delay)).collect();
            let bytes = config(Unlisted::Unlimited, &mints, &timings);
            let parsed = GuardConfig::parse(&bytes).unwrap();

            proptest::prop_assert_eq!(parsed.mints().unwrap(), mints.as_slice());
            proptest::prop_assert_eq!(parsed.timings().unwrap(), timings.as_slice());
        }
    }
}
