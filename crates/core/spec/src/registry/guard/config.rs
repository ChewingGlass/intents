//! The guard's rules for one scope: a spending limit for each listed mint, what an unlisted mint
//! may lose, and the delay and cooldown of each listed interface. The rules are sorted by key, so a
//! hook finds one with a binary search, and a config with few rules costs little to read.

use bytemuck::{Pod, Zeroable};

use super::codes::{MintMode, Unlisted};
use crate::chain::token::WRAPPED_SOL;
use crate::limits::{GUARD_MINT_RULES, GUARD_MIN_SOL_CAP_LAMPORTS, GUARD_SCHEDULE_WINDOW_SECONDS, GUARD_TIMING_RULES};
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

/// The scope key of `solana.org/guard.schedule@^1`. A delay on it would need a schedule to schedule,
/// so no delayed intent could run. The scope guard's tests pin it.
pub const SCHEDULE_INTERFACE_KEY: [u8; 32] = [
    0x94, 0xa8, 0x2f, 0xf3, 0xe1, 0x8d, 0x3d, 0x93, 0xc2, 0xa5, 0x4e, 0x51, 0xe0, 0xa5, 0xb8, 0x62, 0x07, 0x08, 0xed,
    0xe4, 0xe2, 0x9c, 0xdf, 0x4e, 0x5c, 0x1f, 0x80, 0x65, 0x40, 0x9d, 0x3b, 0xaa,
];

/// The scope key of `solana.org/scope.removeGuard@^1`. A delay on it can keep the guard for ever, so a
/// config cannot hold one. The scope guard's tests pin it.
pub const REMOVE_GUARD_INTERFACE_KEY: [u8; 32] = [
    0x17, 0xca, 0x9c, 0x4d, 0xdc, 0xf9, 0xba, 0xa0, 0x9b, 0xb3, 0x7d, 0xab, 0xeb, 0x30, 0x5b, 0x85, 0x64, 0x86, 0x60,
    0xc0, 0x8c, 0x36, 0x0f, 0x5c, 0x2e, 0x53, 0x9f, 0x34, 0x19, 0xf1, 0x20, 0x8b,
];

/// Why a rule set cannot be a guard's config. Each one would mislead the signer or could refuse the
/// call that changes or removes the guard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulesProblem {
    /// The tables are not sorted by key, a rule is malformed, or a timing names no interface.
    Malformed,
    /// `Refuse` without a cap on SOL refuses the SOL of each call's fees.
    NoSolCap,
    /// The SOL cap is a percent, or an amount below `GUARD_MIN_SOL_CAP_LAMPORTS`.
    SolCapTooLow,
    /// The guard counts wrapped SOL as SOL, so a cap on the wrapped SOL mint limits nothing.
    WrappedSolCap,
    /// A delay or a cooldown of `GUARD_SCHEDULE_WINDOW_SECONDS` or more. No schedule lives long enough
    /// for such a delay, and a lock may keep such a cooldown for ever.
    TimingTooLong,
    /// A delay on `guard.schedule`.
    DelayedSchedule,
    /// A delay on `scope.removeGuard`.
    DelayedGuardRemoval,
}

/// Why `mints` and `timings` under `unlisted` cannot be a guard's config, or `None`.
pub fn rules_problem(unlisted: Unlisted, mints: &[MintRuleV1], timings: &[TimingRuleV1]) -> Option<RulesProblem> {
    let sorted_mints = mints.windows(2).all(|pair| matches!(pair, [left, right] if left.mint.0 < right.mint.0));
    let sorted_timings =
        timings.windows(2).all(|pair| matches!(pair, [left, right] if left.interface < right.interface));
    let well_formed = sorted_mints
        && sorted_timings
        && mints.iter().all(MintRuleV1::validates)
        && timings.iter().all(|timing| timing.interface != [0; 32]);
    let sol = mints.iter().find(|rule| rule.mint == NATIVE_MINT);
    let short = |seconds: &PodU32| seconds.get() < GUARD_SCHEDULE_WINDOW_SECONDS;
    let delays = |key: &[u8; 32]| timings.iter().any(|timing| timing.interface == *key && timing.delay.get() > 0);

    if !well_formed {
        Some(RulesProblem::Malformed)
    } else if unlisted == Unlisted::Refuse && sol.is_none() {
        Some(RulesProblem::NoSolCap)
    } else if sol
        .is_some_and(|rule| rule.mode.get() != Ok(MintMode::Amount) || rule.limit.get() < GUARD_MIN_SOL_CAP_LAMPORTS)
    {
        Some(RulesProblem::SolCapTooLow)
    } else if mints.iter().any(|rule| rule.mint == WRAPPED_SOL) {
        Some(RulesProblem::WrappedSolCap)
    } else if !timings.iter().all(|timing| short(&timing.delay) && short(&timing.cooldown)) {
        Some(RulesProblem::TimingTooLong)
    } else if delays(&SCHEDULE_INTERFACE_KEY) {
        Some(RulesProblem::DelayedSchedule)
    } else if delays(&REMOVE_GUARD_INTERFACE_KEY) {
        Some(RulesProblem::DelayedGuardRemoval)
    } else {
        None
    }
}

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
    /// Counts each write of the rules, so a reader can tell that they changed.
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
    /// The rules pass `rules_problem`.
    fn validate(config: &GuardConfig<'_>) -> Result<(), SpecError> {
        config.check_layout()?;
        config.check_limits().map_err(|_| SpecError::TooLarge)?;
        let problem = rules_problem(config.unlisted()?, config.mints()?, config.timings()?);

        match config.fixed().version == GUARD_CONFIG_VERSION && problem.is_none() {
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

    /// A SOL cap of `extra` lamports above the floor.
    fn sol(extra: u64) -> MintRuleV1 {
        rule(0, GUARD_MIN_SOL_CAP_LAMPORTS.saturating_add(extra))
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
        let sol = rule(0, GUARD_MIN_SOL_CAP_LAMPORTS);
        let parsed = |bytes: &[u8]| GuardConfig::parse(bytes).map(|_| ());

        assert_eq!(parsed(&config(Unlisted::Refuse, &[sol, rule(3, 5)], &[timing(1, 9)])), Ok(()));
        assert!(parsed(&config(Unlisted::Refuse, &[rule(3, 5), sol], &[])).is_err());
        assert!(parsed(&config(Unlisted::Refuse, &[sol, sol], &[])).is_err());
        assert!(parsed(&config(Unlisted::Refuse, &[rule(3, 5)], &[])).is_err());
        assert_eq!(parsed(&config(Unlisted::Unlimited, &[rule(3, 5)], &[])), Ok(()));
        assert!(parsed(&config(Unlisted::Unlimited, &[], &[timing(2, 1), timing(1, 1)])).is_err());
    }

    #[test]
    fn a_rule_set_that_could_lock_the_guard_or_mislead_its_signer_is_refused() {
        let sol = rule(0, GUARD_MIN_SOL_CAP_LAMPORTS);
        let low = rule(0, GUARD_MIN_SOL_CAP_LAMPORTS - 1);
        let percent = MintRuleV1 { mode: Checked::new(MintMode::Percent), limit: PodU64::new(1), ..sol };
        let wrapped = MintRuleV1 { mint: WRAPPED_SOL, ..rule(1, 5) };
        let long = |delay: u32, cooldown: u32| TimingRuleV1 { cooldown: PodU32::new(cooldown), ..timing(1, delay) };
        let schedule = TimingRuleV1 { interface: SCHEDULE_INTERFACE_KEY, ..timing(1, 1) };
        let problem =
            |unlisted, mints: &[MintRuleV1], timings: &[TimingRuleV1]| rules_problem(unlisted, mints, timings);

        assert_eq!(problem(Unlisted::Refuse, &[rule(3, 5)], &[]), Some(RulesProblem::NoSolCap));
        assert_eq!(problem(Unlisted::Unlimited, &[low], &[]), Some(RulesProblem::SolCapTooLow));
        assert_eq!(problem(Unlisted::Unlimited, &[percent], &[]), Some(RulesProblem::SolCapTooLow));
        assert_eq!(problem(Unlisted::Unlimited, &[wrapped], &[]), Some(RulesProblem::WrappedSolCap));
        let window = GUARD_SCHEDULE_WINDOW_SECONDS;
        assert_eq!(problem(Unlisted::Unlimited, &[], &[long(window, 0)]), Some(RulesProblem::TimingTooLong));
        assert_eq!(problem(Unlisted::Unlimited, &[], &[long(0, window)]), Some(RulesProblem::TimingTooLong));
        assert_eq!(problem(Unlisted::Unlimited, &[], &[schedule]), Some(RulesProblem::DelayedSchedule));
        let removal = TimingRuleV1 { interface: REMOVE_GUARD_INTERFACE_KEY, ..timing(1, 1) };
        assert_eq!(problem(Unlisted::Unlimited, &[], &[removal]), Some(RulesProblem::DelayedGuardRemoval));
        let schedule_cooldown = TimingRuleV1 { delay: PodU32::new(0), cooldown: PodU32::new(1), ..schedule };
        assert_eq!(problem(Unlisted::Refuse, &[sol], &[long(window - 1, window - 1), schedule_cooldown]), None);
    }

    #[test]
    fn a_config_finds_each_cap_and_timing() {
        let bytes = config(Unlisted::Refuse, &[sol(10), rule(3, 5)], &[timing(1, 9)]);
        let parsed = GuardConfig::parse(&bytes).unwrap();

        assert_eq!(parsed.cap(&Address([3; 32])), Ok(Cap::Rule(&rule(3, 5))));
        assert_eq!(parsed.cap(&Address([4; 32])), Ok(Cap::Nothing));
        assert_eq!(parsed.timing(&[1; 32]), Ok(Some(&timing(1, 9))));
        assert_eq!(parsed.timing(&[2; 32]), Ok(None));
    }

    #[test]
    fn a_narrower_config_caps_no_mint_higher_and_delays_no_interface_less() {
        let old_bytes = config(Unlisted::Refuse, &[sol(10), rule(3, 5)], &[timing(1, 9)]);
        let old = GuardConfig::parse(&old_bytes).unwrap();
        let narrower = |unlisted, mints: &[MintRuleV1], timings: &[TimingRuleV1]| {
            let bytes = config(unlisted, mints, timings);
            GuardConfig::parse(&bytes).unwrap().no_wider_than(&old).unwrap()
        };

        assert!(narrower(Unlisted::Refuse, &[sol(10)], &[timing(1, 9), timing(2, 1)]));
        assert!(narrower(Unlisted::Refuse, &[sol(9), rule(3, 5)], &[timing(1, 10)]));
        assert!(!narrower(Unlisted::Refuse, &[sol(11), rule(3, 5)], &[timing(1, 9)]));
        assert!(!narrower(Unlisted::Refuse, &[sol(10), rule(3, 5), rule(4, 1)], &[timing(1, 9)]));
        assert!(!narrower(Unlisted::Refuse, &[sol(10), rule(3, 5)], &[]));
        assert!(!narrower(Unlisted::Unlimited, &[sol(10), rule(3, 5)], &[timing(1, 9)]));
    }

    #[test]
    fn under_unlimited_unlisted_mints_a_removed_rule_widens() {
        let old_bytes = config(Unlisted::Unlimited, &[rule(3, 5)], &[]);
        let old = GuardConfig::parse(&old_bytes).unwrap();
        let removed = config(Unlisted::Unlimited, &[], &[]);
        let added = config(Unlisted::Unlimited, &[rule(3, 5), rule(4, 1)], &[]);
        let refusing = config(Unlisted::Refuse, &[sol(1)], &[]);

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
            limits in proptest::collection::btree_map(1..=u8::MAX, 1..u64::MAX, 0..GUARD_MINT_RULES),
            delays in proptest::collection::btree_map(1..=u8::MAX, 0..GUARD_SCHEDULE_WINDOW_SECONDS, 0..GUARD_TIMING_RULES),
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
