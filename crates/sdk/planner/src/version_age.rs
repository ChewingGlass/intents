//! The minimum version age of the declared principal's governing scope, as the registry applies it
//! (`DESIGN.md`, 4.7.7). The service picks versions with [`resolve_caret`], and the planner checks
//! each step with [`check_step`], so a plan never names a version or a builder deploy that the
//! registry refuses as too young. `fixtures/registry/version_resolution.rs` holds the cases that
//! this module and the registry both pass.

use core::num::NonZeroU64;

use intents_engine::{Chain, Recipe};
use intents_registry_client::{IndexView, VersionEntry};
use intents_spec::chain::loader::program_data_slot;
use intents_spec::registry::scope::{Enforcement, Scope, ScopeHeader, ScopeOp};
use intents_spec::wire::{DocumentKind, SemverV1};
use intents_spec::Address;

use crate::programs::{clock_slot, clock_unix_seconds};
use crate::{PlanError, REGISTRY_PROGRAM};

/// The minimums of a governing scope: a version's age in seconds, and a builder deploy's age in
/// slots, because the program data records a deploy only as a slot. Zero is no minimum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MinimumAge {
    pub version_seconds: u64,
    pub builder_slots: u64,
}

impl MinimumAge {
    pub const NONE: Self = Self { version_seconds: 0, builder_slots: 0 };

    fn of(header: &ScopeHeader) -> Self {
        Self {
            version_seconds: header.minimum_version_age_seconds.get(),
            builder_slots: header.minimum_builder_age_slots.get(),
        }
    }

    /// Whether `self` waits longer than `other` for a version or for a deploy.
    fn exceeds(self, other: Self) -> bool {
        self.version_seconds > other.version_seconds || self.builder_slots > other.builder_slots
    }
}

/// The minimums of a governing scope at the Clock's unix time `now` and slot `now_slot`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VersionAge {
    pub minimum: MinimumAge,
    pub now: u64,
    pub now_slot: u64,
}

impl VersionAge {
    pub const NONE: Self = Self { minimum: MinimumAge::NONE, now: 0, now_slot: 0 };

    /// `minimum` at the Clock sysvar whose account data is `clock`.
    pub fn at(minimum: MinimumAge, clock: &[u8]) -> Result<Self, PlanError> {
        Ok(Self { minimum, now: clock_unix_seconds(clock)?, now_slot: clock_slot(clock)? })
    }

    pub fn is_none(self) -> bool {
        self.minimum == MinimumAge::NONE
    }

    /// The seconds until a version released at `released_at` is old enough, or zero when it is.
    pub fn seconds_left(self, released_at: u64) -> u64 {
        wait(self.minimum.version_seconds, released_at, self.now)
    }

    pub fn admits(self, released_at: u64) -> bool {
        self.seconds_left(released_at) == 0
    }

    /// The slots until a builder deployed at `deployed_slot` is old enough, or zero when it is.
    pub fn builder_slots_left(self, deployed_slot: u64) -> u64 {
        wait(self.minimum.builder_slots, deployed_slot, self.now_slot)
    }
}

fn wait(minimum: u64, released: u64, now: u64) -> u64 {
    match minimum {
        0 => 0,
        minimum => released.saturating_add(minimum).saturating_sub(now),
    }
}

/// The cluster's measured time of one slot. Slot times change, so each time that it gives is an
/// estimate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotTime {
    micros_per_slot: NonZeroU64,
}

impl SlotTime {
    /// The mean of performance samples that saw `slots` slots in `seconds` seconds.
    pub fn measured(slots: u64, seconds: u64) -> Option<Self> {
        let micros = seconds.checked_mul(1_000_000)?.checked_div(slots)?;

        NonZeroU64::new(micros).map(|micros_per_slot| Self { micros_per_slot })
    }

    pub fn estimated_seconds(self, slots: u64) -> u64 {
        slots.saturating_mul(self.micros_per_slot.get()) / 1_000_000
    }
}

/// A version that the minimum holds back, and the seconds until it is old enough.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldBack {
    pub version: SemverV1,
    pub seconds_left: u64,
}

/// The version that a range resolves to, and the newest version of the range when it is too young.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub entry: VersionEntry,
    pub held_back: Option<HeldBack>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unresolved {
    /// The range holds no live version up to the head. The registry fails with `InterfaceNotResolved`.
    NoVersion,
    /// The range holds versions, and none is old enough. The registry fails with `VersionTooNew`.
    TooNew(HeldBack),
}

/// The version that the caret range `^lowest` resolves to, as the registry's `resolve_caret` does:
/// the newest version of the range that is not removed, not above the head, and old enough.
pub fn resolve_caret(index: &IndexView<'_>, lowest: SemverV1, age: VersionAge) -> Result<Resolved, Unresolved> {
    let head = index.head().ok_or(Unresolved::NoVersion)?;
    let in_range: Vec<VersionEntry> = index
        .versions()
        .filter(|entry| !entry.removed && lowest.caret_accepts(entry.version) && entry.version <= head)
        .collect();
    let newest = in_range.last().ok_or(Unresolved::NoVersion)?;
    let held_back =
        |entry: &VersionEntry| HeldBack { version: entry.version, seconds_left: age.seconds_left(entry.released_at) };
    let resolved = in_range.iter().rev().find(|entry| age.admits(entry.released_at));

    match resolved {
        Some(entry) => Ok(Resolved { entry: *entry, held_back: (entry != newest).then(|| held_back(newest)) }),
        None => Err(Unresolved::TooNew(held_back(newest))),
    }
}

/// What reading a governing scope needs: more accounts, or the minimums.
pub enum ScopeRead {
    Fetch(Vec<Address>),
    Minimum(MinimumAge),
}

/// The minimum of the scope that governs `principal` in `execute`: its own scope's, or the followed
/// scope's. An unscoped or unenforced principal has none.
pub fn governing_minimum<C: Chain>(chain: &C, principal: &Address) -> Result<ScopeRead, PlanError> {
    let own_address =
        intents_registry_client::own_scope_address(principal).map_err(|_| PlanError::NoRegistryAddress)?;
    let Some(own) = scope(chain, &own_address)? else { return Ok(ScopeRead::Fetch(vec![own_address])) };
    let Some(own) = own else { return Ok(ScopeRead::Minimum(MinimumAge::NONE)) };
    if own.header.enforcement()? == Enforcement::Unenforced {
        return Ok(ScopeRead::Minimum(MinimumAge::NONE));
    }

    let governing = match own.header.follows() {
        None => own,
        Some(followed) => match scope(chain, &followed)? {
            None => return Ok(ScopeRead::Fetch(vec![followed])),
            Some(scope) => scope.ok_or(PlanError::Unresolved)?,
        },
    };

    Ok(ScopeRead::Minimum(MinimumAge::of(governing.header)))
}

/// The principal's own label book when the scope that governs it limits an input to that book, so
/// that `execute` names the book. The text checks of the registry read the scope whatever its
/// enforcement, so an unenforced scope counts too.
pub(crate) fn limited_book<C: Chain>(chain: &C, principal: &Address) -> Result<LimitedBook, PlanError> {
    let own_address =
        intents_registry_client::own_scope_address(principal).map_err(|_| PlanError::NoRegistryAddress)?;
    let Some(own) = scope(chain, &own_address)? else { return Ok(LimitedBook::Fetch(vec![own_address])) };
    let Some(own) = own else { return Ok(LimitedBook::Read(None)) };
    let governing = match own.header.follows() {
        None => own,
        Some(followed) => match scope(chain, &followed)? {
            None => return Ok(LimitedBook::Fetch(vec![followed])),
            Some(scope) => scope.ok_or(PlanError::Unresolved)?,
        },
    };
    let limits = governing.entries.iter().flat_map(|entry| entry.limits().unwrap_or_default());
    let reads_book = limits.into_iter().any(|limit| limit.op() == Ok(ScopeOp::InLabelBook));
    let book = intents_registry_client::labels_address(principal, "").map_err(|_| PlanError::NoRegistryAddress)?;

    Ok(LimitedBook::Read(reads_book.then_some(book)))
}

/// The accounts that [`limited_book`] reads next, or the book.
pub(crate) enum LimitedBook {
    Fetch(Vec<Address>),
    Read(Option<Address>),
}

/// `None` while the chain does not hold the account, then the scope, or `None` for an account that
/// is no registry scope.
fn scope<'c, C: Chain>(chain: &'c C, address: &Address) -> Result<Option<Option<Scope<'c>>>, PlanError> {
    let Some(account) = chain.account(address) else { return Ok(None) };
    if *account.owner != REGISTRY_PROGRAM {
        return Ok(Some(None));
    }

    Ok(Some(Some(Scope::parse(account.data)?)))
}

/// The indexes and the builder's program data of one step, which [`check_step`] reads.
pub(crate) struct StepIndexes {
    pub(crate) interface: Address,
    pub(crate) implementation: Address,
    /// The program data of a program recipe's builder. The registry's own code is exempt.
    pub(crate) builder_data: Option<Address>,
}

/// Fails unless the step's versions and its builder's deploy are old enough for `age`, as the
/// registry checks them: the implementation version, the interface version that its range
/// resolves to, and the last deploy of the builder.
pub(crate) fn check_step<C: Chain>(
    recipe: &Recipe<'_>,
    chain: &C,
    indexes: &StepIndexes,
    age: VersionAge,
) -> Result<(), PlanError> {
    let implementation_id = recipe.implementation().id();
    let index = |address: &Address| {
        let account = chain.account(address).filter(|account| *account.owner == REGISTRY_PROGRAM);

        account.and_then(|account| IndexView::parse(account.data).ok()).ok_or(PlanError::Unresolved)
    };

    let implementation = index(&indexes.implementation)?;
    let entry = implementation.entry(&implementation_id.version).ok_or(PlanError::Unresolved)?;
    too_new(DocumentKind::Implementation, entry.version, age.seconds_left(entry.released_at))?;

    let named = recipe.interface().id().version;
    let lowest = recipe.implementation().implements().version;
    match resolve_caret(&index(&indexes.interface)?, lowest, age) {
        Ok(resolved) if resolved.entry.version == named => Ok(()),
        Ok(resolved) => Err(PlanError::InterfaceVersion { named, resolved: resolved.entry.version }),
        Err(Unresolved::NoVersion) => Err(PlanError::InterfaceVersion { named, resolved: SemverV1::default() }),
        Err(Unresolved::TooNew(held)) => too_new(DocumentKind::Interface, held.version, held.seconds_left),
    }?;

    let Some(data) = indexes.builder_data else { return Ok(()) };
    let account = chain.account(&data).ok_or(PlanError::Unresolved)?;
    let deployed = program_data_slot(account.data).ok_or(PlanError::BuilderDeployment(data))?;

    match age.builder_slots_left(deployed) {
        0 => Ok(()),
        slots_left => Err(PlanError::BuilderTooNew { program_data: data, slots_left }),
    }
}

fn too_new(kind: DocumentKind, version: SemverV1, seconds_left: u64) -> Result<(), PlanError> {
    match seconds_left {
        0 => Ok(()),
        seconds_left => Err(PlanError::VersionTooNew { kind, version, seconds_left }),
    }
}

/// Fails when the scope of `principal`, which is not the declared principal, waits longer than
/// `declared`. The registry checks each step's versions against the declared principal's minimum
/// only. `chain` holds the accounts of [`governing_minimum`].
pub(crate) fn check_principal<C: Chain>(chain: &C, principal: &Address, declared: VersionAge) -> Result<(), PlanError> {
    match governing_minimum(chain, principal)? {
        ScopeRead::Minimum(minimum) if minimum.exceeds(declared.minimum) => {
            Err(PlanError::MinimumNotDeclared(*principal))
        }
        ScopeRead::Minimum(_) => Ok(()),
        ScopeRead::Fetch(_) => Err(PlanError::Unresolved),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use intents_registry_client::INDEX_DISCRIMINATOR;
    use intents_spec::wire::PodU16;

    /// One case of `fixtures/registry/version_resolution.rs`: an index, the minimum and the unix time,
    /// and the version that `^1.0.0` resolves to. The registry's index tests read the same file.
    struct Case {
        versions: &'static [(u16, u16, u16, u64, bool)],
        head: Option<(u16, u16, u16)>,
        age: Option<(u64, u64)>,
        expected: Expected,
    }

    enum Expected {
        Resolves((u16, u16, u16)),
        NotResolved,
        TooNew,
    }

    use Expected::{NotResolved, Resolves, TooNew};

    const CASES: &[Case] = &include!("../../../../fixtures/registry/version_resolution.rs");

    fn semver((major, minor, patch): (u16, u16, u16)) -> SemverV1 {
        SemverV1 { major: PodU16::new(major), minor: PodU16::new(minor), patch: PodU16::new(patch) }
    }

    /// An index account as the registry lays it out: the fixed part, then one 25-byte entry for each
    /// version, oldest first.
    fn index_bytes(case: &Case) -> Vec<u8> {
        let semver_bytes = |version: SemverV1| [version.major.0, version.minor.0, version.patch.0].concat();
        let entries: Vec<u8> = case
            .versions
            .iter()
            .flat_map(|&(major, minor, patch, released, removed)| {
                let version = semver_bytes(semver((major, minor, patch)));

                [version, vec![0; 8], vec![0, u8::from(removed), 0], released.to_le_bytes().to_vec()].concat()
            })
            .collect();
        let fixed = [
            &INDEX_DISCRIMINATOR[..],
            &[u8::from(DocumentKind::Interface)],
            &[0; 32 * 5],
            &[0, u8::from(case.head.is_some())],
            &semver_bytes(semver(case.head.unwrap_or_default())),
            &u32::try_from(case.versions.len()).unwrap().to_le_bytes(),
            &[0; 1 + 32 + 8 + 1],
            &u32::try_from(entries.len()).unwrap().to_le_bytes(),
        ]
        .concat();

        [fixed, entries].concat()
    }

    #[test]
    fn a_range_resolves_as_the_registry_resolves_it() {
        for case in CASES {
            let bytes = index_bytes(case);
            let index = IndexView::parse(&bytes).unwrap();
            let age = case.age.map_or(VersionAge::NONE, |(version_seconds, now)| seconds_age(version_seconds, now));
            let resolved = resolve_caret(&index, semver((1, 0, 0)), age);

            match (&case.expected, resolved) {
                (Resolves(version), Ok(resolved)) => assert_eq!(resolved.entry.version, semver(*version)),
                (NotResolved, Err(Unresolved::NoVersion)) | (TooNew, Err(Unresolved::TooNew(_))) => (),
                (_, other) => panic!("{:?} resolved to {other:?}", case.versions),
            }
        }
    }

    #[test]
    fn a_resolution_names_the_newest_version_that_it_holds_back() {
        let case = Case {
            versions: &[(1, 0, 0, 0, false), (1, 1, 0, 60, false)],
            head: Some((1, 1, 0)),
            age: None,
            expected: NotResolved,
        };
        let bytes = index_bytes(&case);
        let index = IndexView::parse(&bytes).unwrap();
        let resolved = resolve_caret(&index, semver((1, 0, 0)), seconds_age(50, 100));

        assert_eq!(resolved.unwrap().held_back, Some(HeldBack { version: semver((1, 1, 0)), seconds_left: 10 }));
    }

    #[test]
    fn a_slot_time_is_the_mean_of_its_samples() {
        let measured = SlotTime::measured(3000, 600).unwrap();

        assert_eq!(measured.estimated_seconds(216_000), 43_200);
        assert_eq!(SlotTime::measured(0, 600), None);
        assert_eq!(SlotTime::measured(3000, 0), None);
    }

    fn seconds_age(version_seconds: u64, now: u64) -> VersionAge {
        VersionAge { minimum: MinimumAge { version_seconds, builder_slots: 0 }, now, now_slot: 0 }
    }

    #[test]
    fn a_release_is_old_enough_once_the_minimum_passed() {
        let age = VersionAge { minimum: MinimumAge { version_seconds: 50, builder_slots: 20 }, now: 100, now_slot: 30 };

        assert!(age.admits(50) && !age.admits(51) && age.seconds_left(51) == 1);
        assert!(age.builder_slots_left(10) == 0 && age.builder_slots_left(11) == 1);
        assert!(VersionAge::NONE.admits(u64::MAX) && !seconds_age(1, 0).admits(0));
        assert_eq!(seconds_age(u64::MAX, 5).seconds_left(u64::MAX), u64::MAX - 5);
    }

    #[test]
    fn a_longer_wait_for_either_release_exceeds_a_minimum() {
        let declared = MinimumAge { version_seconds: 60, builder_slots: 150 };

        assert!(MinimumAge { version_seconds: 61, ..declared }.exceeds(declared));
        assert!(MinimumAge { builder_slots: 151, ..declared }.exceeds(declared));
        assert!(!declared.exceeds(declared) && !MinimumAge::NONE.exceeds(declared));
    }
}
