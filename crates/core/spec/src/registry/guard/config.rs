//! The guard's rules for one scope: a spending limit for each listed mint, what an unlisted mint
//! may lose, and the delay and cooldown of each listed interface. The rules are sorted by key, so a
//! hook finds one with a binary search, and a config with few rules costs little to read.

use bytemuck::{Pod, Zeroable};

use super::codes::{MintMode, Unlisted};
use crate::chain::token::WRAPPED_SOL;
use crate::limits::{GUARD_MINT_RULES, GUARD_MIN_SOL_CAP_LAMPORTS, GUARD_TIMING_LIMIT_SECONDS, GUARD_TIMING_RULES};
use crate::values::mint::NATIVE_MINT;
use crate::wire::document::{CheckedPart, DocumentView};
use crate::wire::{Checked, DocumentHeaderV1, PodU32, PodU64, Reserved};
use crate::{document, Address, Entry, SpecError, Table};

/// The value of `ConfigV1.version` before the config became a document. A document's header holds
/// the spec version instead, and this byte names the guard's own version.
pub const GUARD_CONFIG_VERSION: u8 = 3;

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
    /// The unix seconds of the write that last raised the delay. A schedule made before it does not
    /// count, so no schedule made under a shorter delay can meet a longer one.
    pub delay_since: PodU64,
}

const BASIS_POINTS: u64 = 10_000;

/// The scope key of `solana.org/guard.schedule@^1`. A delay on it would need a schedule to schedule,
/// so no delayed intent could run. The scope guard's tests pin it.
pub const SCHEDULE_INTERFACE_KEY: [u8; 32] = [
    0x94, 0xa8, 0x2f, 0xf3, 0xe1, 0x8d, 0x3d, 0x93, 0xc2, 0xa5, 0x4e, 0x51, 0xe0, 0xa5, 0xb8, 0x62, 0x07, 0x08, 0xed,
    0xe4, 0xe2, 0x9c, 0xdf, 0x4e, 0x5c, 0x1f, 0x80, 0x65, 0x40, 0x9d, 0x3b, 0xaa,
];

/// The scope key of `solana.org/guard.schedule@^2`, whose schedule states the action that it lets run.
pub const SCHEDULE_V2_INTERFACE_KEY: [u8; 32] = [
    0x89, 0x88, 0x5b, 0xc6, 0x64, 0x11, 0x0f, 0x13, 0x02, 0xf3, 0x56, 0x3a, 0x3a, 0x1a, 0x2e, 0x18, 0xd4, 0xd6, 0xcd,
    0x66, 0xcd, 0x58, 0xc4, 0xdc, 0xbc, 0x76, 0x41, 0x46, 0xed, 0xdd, 0x46, 0x99,
];

/// The scope key of `solana.org/scope.removeGuard@^1`. A delay or a cooldown on it can keep the guard
/// for ever, so a config cannot add one. The scope guard's tests pin it.
pub const REMOVE_GUARD_INTERFACE_KEY: [u8; 32] = [
    0x17, 0xca, 0x9c, 0x4d, 0xdc, 0xf9, 0xba, 0xa0, 0x9b, 0xb3, 0x7d, 0xab, 0xeb, 0x30, 0x5b, 0x85, 0x64, 0x86, 0x60,
    0xc0, 0x8c, 0x36, 0x0f, 0x5c, 0x2e, 0x53, 0x9f, 0x34, 0x19, 0xf1, 0x20, 0x8b,
];

/// The scope key of `solana.org/guard.cancelSchedule@^1`. The registry renders its action without
/// the checks of a run, and only its step can call the registry's `guard_cancel`.
pub const CANCEL_SCHEDULE_INTERFACE_KEY: [u8; 32] = [
    0x86, 0x6e, 0x4f, 0x40, 0x24, 0xf9, 0x40, 0x11, 0x01, 0x39, 0x0b, 0x02, 0x97, 0x81, 0xd9, 0x0e, 0xd5, 0x50, 0x30,
    0x9c, 0xdf, 0x08, 0xcd, 0x37, 0x89, 0xcd, 0x46, 0xa4, 0xfc, 0xef, 0xd0, 0x4f,
];

/// The scope key of `solana.org/guard.cancelByVersion@^1`, which cancels each schedule of an action
/// of one pair of version accounts. Only its step can call the registry's `guard_cancel_by_version`.
pub const CANCEL_BY_VERSION_INTERFACE_KEY: [u8; 32] = [
    0xc0, 0x87, 0xdf, 0xf5, 0x82, 0xce, 0x78, 0xe4, 0xf0, 0x6d, 0x34, 0x00, 0x2f, 0x57, 0xf2, 0x7c, 0xaf, 0x26, 0xd7,
    0x30, 0x05, 0x01, 0xd8, 0x7c, 0x94, 0x63, 0x01, 0xaa, 0x4d, 0x86, 0x4c, 0x3a,
];

/// The solana.org interfaces that only cancel or tighten. A delay or a cooldown on one would let a
/// thief with the owner's key slow the owner's defence, such as the cancel of a scheduled drain. The
/// guard's `set_timing` refuses one at every major, and a config refuses the keys below.
pub const DEFENCE_INTERFACE_NAMES: [&str; 13] = [
    "guard.cancelSchedule",
    "guard.cancelByVersion",
    "scope.cancelChange",
    "scope.setLock",
    "scope.story.freeze",
    "scope.story.allowLessOnly",
    "scope.story.blockAction",
    "scope.story.blockProvider",
    "scope.story.sendToLabeled",
    "scope.story.limitSend",
    "scope.addGuard",
    "guard.blockUnlistedTokens",
    "labels.remove",
];

/// The scope keys of [`DEFENCE_INTERFACE_NAMES`] at their current majors, in the same order. A
/// config cannot time one. The scope guard's tests pin each key.
pub const DEFENCE_INTERFACE_KEYS: [[u8; 32]; 13] = [
    CANCEL_SCHEDULE_INTERFACE_KEY,
    CANCEL_BY_VERSION_INTERFACE_KEY,
    // solana.org/scope.cancelChange@^1
    [
        0x62, 0xe9, 0x13, 0x52, 0x2c, 0x4b, 0xea, 0x52, 0xc0, 0x8f, 0xc3, 0xdc, 0x50, 0xbe, 0x12, 0xa4, 0x4d, 0xa0,
        0x6d, 0x73, 0xe0, 0xb2, 0x7a, 0x2e, 0xef, 0x7f, 0x41, 0xaf, 0x32, 0xf5, 0xb7, 0xf1,
    ],
    // solana.org/scope.setLock@^1
    [
        0x6e, 0xa6, 0xf7, 0x1a, 0xea, 0x74, 0x1f, 0x20, 0x4c, 0x09, 0x86, 0x4b, 0x9f, 0x03, 0xe4, 0xb5, 0x4d, 0xe7,
        0x4c, 0x59, 0x74, 0xb2, 0x22, 0x08, 0x4c, 0x4e, 0x15, 0x4a, 0x3a, 0x44, 0x8d, 0x6c,
    ],
    // solana.org/scope.story.freeze@^1
    [
        0x0b, 0x1b, 0x04, 0x77, 0xac, 0x48, 0x49, 0x0f, 0xe5, 0x6f, 0x55, 0x25, 0x1c, 0x98, 0xa5, 0xc0, 0x0f, 0xa3,
        0xf7, 0x89, 0xde, 0x19, 0xe7, 0x91, 0xcb, 0x0b, 0x2e, 0x37, 0xf1, 0xda, 0x6a, 0x27,
    ],
    // solana.org/scope.story.allowLessOnly@^1
    [
        0xb8, 0x2f, 0x9f, 0x69, 0xa3, 0x0f, 0x6d, 0xd7, 0x45, 0xf8, 0xbf, 0x25, 0xd2, 0x41, 0xf9, 0x10, 0xfd, 0x1f,
        0x31, 0x20, 0xa8, 0xe8, 0x81, 0xb2, 0x19, 0xc0, 0xf7, 0xc3, 0x62, 0x61, 0xdc, 0x99,
    ],
    // solana.org/scope.story.blockAction@^1
    [
        0x30, 0xba, 0x2b, 0x94, 0x2b, 0x17, 0xc0, 0x0f, 0x65, 0xcf, 0xf0, 0x30, 0x68, 0x8c, 0x3d, 0x3e, 0x0e, 0x46,
        0xc5, 0x78, 0x62, 0x90, 0x3f, 0x50, 0x51, 0x53, 0x89, 0xb7, 0x20, 0x6f, 0x76, 0xe2,
    ],
    // solana.org/scope.story.blockProvider@^1
    [
        0x0b, 0x3e, 0x2c, 0x78, 0xbd, 0xa1, 0xa3, 0x22, 0x70, 0x88, 0xbb, 0x3b, 0xfc, 0x52, 0x03, 0x54, 0xeb, 0x2b,
        0x1d, 0x36, 0x49, 0x87, 0x93, 0xb8, 0x7d, 0xf7, 0x60, 0xfa, 0xa8, 0x02, 0x00, 0x6f,
    ],
    // solana.org/scope.story.sendToLabeled@^1
    [
        0x9b, 0xd8, 0x9a, 0x2f, 0xf9, 0xd4, 0x8d, 0xfc, 0x90, 0xb0, 0x12, 0x61, 0x0d, 0x02, 0xec, 0x84, 0x98, 0x8d,
        0x5e, 0x61, 0x06, 0xc3, 0x5d, 0xfa, 0x7b, 0x66, 0x7a, 0x79, 0x8a, 0x2b, 0xec, 0x50,
    ],
    // solana.org/scope.story.limitSend@^2
    [
        0x39, 0x10, 0x06, 0x96, 0x7a, 0xf5, 0xeb, 0xe1, 0x51, 0x9b, 0x6a, 0x31, 0xf0, 0x11, 0x78, 0xa7, 0xf7, 0xbd,
        0xb3, 0x75, 0xc6, 0xed, 0xe3, 0xb0, 0xf4, 0x52, 0x27, 0xc8, 0xdc, 0x5c, 0x47, 0x60,
    ],
    // solana.org/scope.addGuard@^1
    [
        0x43, 0x93, 0xbf, 0x03, 0x3c, 0x65, 0xba, 0x63, 0xa0, 0x15, 0x4a, 0x10, 0xad, 0xfe, 0x99, 0xeb, 0xed, 0x10,
        0xbf, 0x7c, 0xae, 0x10, 0xa1, 0xb4, 0x92, 0xbc, 0xaa, 0x8d, 0xc9, 0x3d, 0xfc, 0xd4,
    ],
    // solana.org/guard.blockUnlistedTokens@^2
    [
        0x61, 0xdd, 0xe0, 0x91, 0xe5, 0x67, 0x40, 0xaf, 0x12, 0x6a, 0x25, 0xb3, 0xcc, 0x66, 0x8e, 0xbf, 0x46, 0x5c,
        0x5d, 0x4b, 0xe5, 0xd8, 0x48, 0xcb, 0x23, 0x61, 0xa7, 0x39, 0xb5, 0xab, 0x04, 0xcf,
    ],
    // solana.org/labels.remove@^1
    [
        0x73, 0x16, 0x9d, 0x6a, 0x2c, 0x13, 0x1c, 0x77, 0xcd, 0xb2, 0x5a, 0x14, 0x30, 0xcd, 0x9f, 0x94, 0xf0, 0x35,
        0x7d, 0x20, 0x68, 0xf7, 0x80, 0x16, 0xd3, 0x7d, 0xae, 0x17, 0xb8, 0xd4, 0xc6, 0x9e,
    ],
];

/// Why a rule set cannot be a guard's config. Each one would mislead the signer or could refuse the
/// call that changes or removes the guard. The three timing problems are of one rule each
/// ([`TimingRuleV1::problem`]), and a write refuses only a timing that it adds or changes.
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
    /// A delay or a cooldown of `GUARD_TIMING_LIMIT_SECONDS` or more. A pending scope change cannot
    /// wait for such a timing, and a lock may keep such a cooldown for ever.
    TimingTooLong,
    /// A delay on `guard.schedule`.
    DelayedSchedule,
    /// A delay or a cooldown on `scope.removeGuard`. With a loosening delay, a cooldown of twice
    /// that delay or more lets the waiting removal expire before its second signature can run.
    TimedGuardRemoval,
    /// A delay or a cooldown on an action of [`DEFENCE_INTERFACE_KEYS`].
    TimedDefence,
}

/// Why `mints` and `timings` under `unlisted` cannot be a guard's config, or `None`. It does not judge
/// a timing by its values: see [`added_timing_problem`].
pub fn rules_problem(unlisted: Unlisted, mints: &[MintRuleV1], timings: &[TimingRuleV1]) -> Option<RulesProblem> {
    let sorted_mints = mints.windows(2).all(|pair| matches!(pair, [left, right] if left.mint.0 < right.mint.0));
    let sorted_timings =
        timings.windows(2).all(|pair| matches!(pair, [left, right] if left.interface < right.interface));
    let well_formed = sorted_mints
        && sorted_timings
        && mints.iter().all(MintRuleV1::validates)
        && timings.iter().all(|timing| timing.interface != [0; 32]);
    let sol = mints.iter().find(|rule| rule.mint == NATIVE_MINT);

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
    } else {
        None
    }
}

/// The problem of the first timing of `next` that `stored` does not hold, or `None`. A stored timing
/// with a problem stays until a write removes it, so a write that keeps it or removes it passes.
pub fn added_timing_problem(next: &[TimingRuleV1], stored: &[TimingRuleV1]) -> Option<RulesProblem> {
    next.iter().filter(|timing| !stored.contains(timing)).find_map(TimingRuleV1::problem)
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
        Self { interface, delay: PodU32::new(0), cooldown: PodU32::new(0), delay_since: PodU64::new(0) }
    }

    /// This rule as a write at `now` stores it over `stored`, the rule of its interface before the
    /// write. A delay above the stored delay starts at `now`. Any other delay keeps the stored start.
    pub fn stamped(self, stored: Option<&Self>, now: u64) -> Self {
        let raised = self.delay.get() > stored.map_or(0, |rule| rule.delay.get());
        let delay_since = match (raised, stored) {
            (true, _) => now,
            (false, Some(stored)) => stored.delay_since.get(),
            (false, None) => 0,
        };

        Self { delay_since: PodU64::new(delay_since), ..self }
    }

    /// Whether a schedule made at `scheduled_at` counts toward the delay.
    pub fn counts_schedule_at(&self, scheduled_at: u64) -> bool {
        scheduled_at >= self.delay_since.get()
    }

    /// Why this rule could refuse the call that changes or removes the guard, or `None`.
    pub fn problem(&self) -> Option<RulesProblem> {
        let short = |seconds: &PodU32| seconds.get() < GUARD_TIMING_LIMIT_SECONDS;
        let timed = self.delay.get() > 0 || self.cooldown.get() > 0;

        match self.interface {
            _ if !short(&self.delay) || !short(&self.cooldown) => Some(RulesProblem::TimingTooLong),
            SCHEDULE_INTERFACE_KEY | SCHEDULE_V2_INTERFACE_KEY if self.delay.get() > 0 => {
                Some(RulesProblem::DelayedSchedule)
            }
            REMOVE_GUARD_INTERFACE_KEY if timed => Some(RulesProblem::TimedGuardRemoval),
            key if timed && DEFENCE_INTERFACE_KEYS.contains(&key) => Some(RulesProblem::TimedDefence),
            _ => None,
        }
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
        // A stored timing with a problem binds no narrowing, so any lock lets a write remove it.
        let timing_of = |config: &GuardConfig<'_>, key: &[u8; 32]| {
            let found = config.timing(key)?.copied().filter(|timing| timing.problem().is_none());

            Ok::<_, SpecError>(found.unwrap_or(TimingRuleV1::none(*key)))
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
        TimingRuleV1 { delay: PodU32::new(delay), ..TimingRuleV1::none([interface; 32]) }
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
        let window = GUARD_TIMING_LIMIT_SECONDS;
        let added = |timing: TimingRuleV1| added_timing_problem(&[timing], &[]);
        assert_eq!(added(long(window, 0)), Some(RulesProblem::TimingTooLong));
        assert_eq!(added(long(0, window)), Some(RulesProblem::TimingTooLong));
        assert_eq!(added(schedule), Some(RulesProblem::DelayedSchedule));
        let stating = TimingRuleV1 { interface: SCHEDULE_V2_INTERFACE_KEY, ..schedule };
        assert_eq!(added(stating), Some(RulesProblem::DelayedSchedule));
        let removal = |delay: u32, cooldown: u32| TimingRuleV1 {
            interface: REMOVE_GUARD_INTERFACE_KEY,
            cooldown: PodU32::new(cooldown),
            ..timing(1, delay)
        };
        assert_eq!(added(removal(1, 0)), Some(RulesProblem::TimedGuardRemoval));
        assert_eq!(added(removal(0, 1)), Some(RulesProblem::TimedGuardRemoval));
        for interface in DEFENCE_INTERFACE_KEYS {
            assert_eq!(added(TimingRuleV1 { interface, ..timing(1, 1) }), Some(RulesProblem::TimedDefence));
            let cooled = TimingRuleV1 { cooldown: PodU32::new(1), ..TimingRuleV1::none(interface) };
            assert_eq!(added(cooled), Some(RulesProblem::TimedDefence));
        }
        let schedule_cooldown = TimingRuleV1 { delay: PodU32::new(0), cooldown: PodU32::new(1), ..schedule };
        assert_eq!(added(schedule_cooldown), None);
        assert_eq!(problem(Unlisted::Refuse, &[sol], &[long(window - 1, window - 1), schedule_cooldown]), None);
    }

    /// A stored timing with a problem does not refuse a write that keeps it, and binds no narrowing,
    /// so a narrow-only scope can remove it.
    #[test]
    fn a_stored_timing_with_a_problem_can_stay_or_go() {
        let removal = TimingRuleV1 { interface: REMOVE_GUARD_INTERFACE_KEY, ..timing(1, 60) };
        let other = timing(2, 9);
        let stored_bytes = config(Unlisted::Unlimited, &[sol(0)], &[other, removal]);
        let without_bytes = config(Unlisted::Unlimited, &[sol(0)], &[other]);
        let stored = GuardConfig::parse_stored(&stored_bytes).unwrap();
        let without = GuardConfig::parse_stored(&without_bytes).unwrap();

        assert_eq!(added_timing_problem(&[other, removal], &[other, removal]), None);
        assert_eq!(added_timing_problem(&[other], &[other, removal]), None);
        let longer = TimingRuleV1 { delay: PodU32::new(61), ..removal };
        assert_eq!(added_timing_problem(&[longer], &[removal]), Some(RulesProblem::TimedGuardRemoval));
        assert_eq!(without.no_wider_than(&stored), Ok(true));
    }

    #[test]
    fn a_raised_delay_starts_at_the_write_and_any_other_delay_keeps_its_start() {
        let stored = timing(1, 60).stamped(None, 100);
        let at = |delay: u32| timing(1, delay).stamped(Some(&stored), 500).delay_since.get();

        assert_eq!(stored.delay_since.get(), 100);
        assert_eq!(timing(1, 0).stamped(None, 100).delay_since.get(), 0);
        assert_eq!((at(61), at(60), at(30), at(0)), (500, 100, 100, 100));
        assert!(stored.counts_schedule_at(100) && !stored.counts_schedule_at(99));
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
            delays in proptest::collection::btree_map(1..=u8::MAX, 0..GUARD_TIMING_LIMIT_SECONDS, 0..GUARD_TIMING_RULES),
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
