//! `VersionIndexV2`: the authorities, the head, and the versions of one interface or
//! implementation. The versions follow the fixed part in version order. An interface index adds
//! its approved implementation addresses, sorted. An implementation index can add builder pins.
//!
//! An entry stays when its version is removed, marked `removed`, so the index refuses to publish that
//! version again. Otherwise a removed version could come back with other bytes under the same id.

use core::ops::{Deref, DerefMut};

use anchor_lang::accounts::SlabSchema;
use anchor_lang::prelude::*;
use bytemuck::{bytes_of, Pod, Zeroable};
use intents_builder::account::AddressOnly;
use intents_spec::builder::pin::{BuilderPin, BuilderPinV1};
use intents_spec::wire::DocumentKind;

use crate::error::RegistryError;
use crate::state::compare_versions;
use crate::state::organization::OrganizationV1;
use crate::state::tail::{insert, remove, TailAccount};
use crate::state::version::version_id;
use crate::state::wire::{PodBool, PodU32, PodU64, SemverV1};

#[account]
pub struct VersionIndexV2 {
    /// `DocumentKind::Interface`, `DocumentKind::Implementation`, or `DocumentKind::Circuit`. It is a
    /// seed.
    pub kind: u8,
    pub organization: Address,
    pub name_hash: [u8; 32],
    pub update_authority: Address,
    /// Zero on an implementation index.
    pub approve_authority: Address,
    /// The interface's index, on an implementation index. It never changes.
    pub interface: Address,
    pub approve_new_versions: PodBool,
    pub has_head: PodBool,
    pub head: SemverV1,
    pub version_count: PodU32,
    /// A deprecated document still plans. Readers warn its callers and name the replacement.
    pub deprecated: PodBool,
    /// The index of the document that replaces this one, of the same kind, or zero.
    pub replaced_by: Address,
    /// The Unix time after which the publisher stops supporting the document, or zero.
    pub end_of_life: PodU64,
    /// Set by a definition pause role. While it holds, no intent that uses the document begins.
    pub paused: PodBool,
}

impl VersionIndexV2 {
    pub fn head(&self) -> Option<&SemverV1> {
        self.has_head.get().then_some(&self.head)
    }

    /// A new index of `kind`. Every other field starts at zero.
    pub fn new(kind: DocumentKind, organization: Address, name_hash: [u8; 32], update_authority: Address) -> Self {
        Self { kind: kind.into(), organization, name_hash, update_authority, ..Self::zeroed() }
    }

    pub fn kind(&self) -> Result<DocumentKind> {
        DocumentKind::try_from(self.kind).map_err(|_| RegistryError::WrongAccount.into())
    }

    /// `organization` must be the index's own. It resolves a stored `Address::default()`.
    pub fn update_authority(&self, organization: &OrganizationV1) -> Address {
        *organization.resolve(&self.update_authority)
    }

    /// `organization` must be the index's own. It resolves a stored `Address::default()`.
    pub fn approve_authority(&self, organization: &OrganizationV1) -> Address {
        *organization.resolve(&self.approve_authority)
    }

    /// The address of the version account of `version` of this index's document.
    pub fn version_address(&self, version: &SemverV1) -> Result<Address> {
        let id = version_id(&self.organization, &self.name_hash, version);
        let seeds = intents_spec::version_seeds(self.kind()?, &id).ok_or(RegistryError::WrongIndexKind)?;

        Ok(anchor_lang::find_program_address(&seeds, &crate::ID).0)
    }

    fn versions_len(&self) -> Result<usize> {
        usize::try_from(self.version_count.get())
            .ok()
            .and_then(|count| count.checked_mul(ENTRY_LEN))
            .ok_or(ProgramError::ArithmeticOverflow)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct VersionEntryV1 {
    pub version: SemverV1,
    pub publish_slot: PodU64,
    pub approved: PodBool,
    pub removed: PodBool,
    /// The trust tier of an implementation's recipe (`RecipeKind::tier`), and zero for an interface.
    pub tier: u8,
    /// The unix time from which the version's age counts: its publish, its approval, or the head
    /// move that released it, whichever came last.
    pub released_at: PodU64,
}

/// The governing scope's minimum ages at the Clock. A version released at `versions_from` or later,
/// in unix seconds, is too young, and so is a builder deployed at `deploys_from` or later, in slots.
/// A zero minimum admits every release, and two zero minimums read no clock.
#[derive(Clone, Copy)]
pub struct ReleaseCutoff {
    versions_from: u64,
    deploys_from: u64,
}

impl ReleaseCutoff {
    pub const NONE: Self = Self { versions_from: NO_CUTOFF, deploys_from: NO_CUTOFF };

    pub fn of(version_seconds: u64, builder_slots: u64) -> Result<Self> {
        if version_seconds == 0 && builder_slots == 0 {
            return Ok(Self::NONE);
        }

        let clock = Clock::get()?;
        let versions_from = young_from(version_seconds, unix_time(&clock)?);

        Ok(Self { versions_from, deploys_from: young_from(builder_slots, clock.slot) })
    }

    pub fn admits_version(self, released_at: u64) -> bool {
        admits(self.versions_from, released_at)
    }

    pub fn admits_deploy(self, deployed_slot: u64) -> bool {
        admits(self.deploys_from, deployed_slot)
    }

    /// Whether every release that `other` refuses, this cutoff refuses too.
    pub fn covers(self, other: Self) -> bool {
        self.versions_from <= other.versions_from && self.deploys_from <= other.deploys_from
    }

    pub fn checks_deploys(self) -> bool {
        self.deploys_from != NO_CUTOFF
    }
}

const NO_CUTOFF: u64 = u64::MAX;

/// The first release, at or after which a release is too young for `minimum` at `now`. Before
/// `minimum` passed, no release is old enough.
fn young_from(minimum: u64, now: u64) -> u64 {
    match minimum {
        0 => NO_CUTOFF,
        minimum => now.checked_sub(minimum).map_or(0, |old_enough| old_enough.saturating_add(1)),
    }
}

fn admits(young_from: u64, released: u64) -> bool {
    young_from == NO_CUTOFF || released < young_from
}

/// The Clock's unix time, which is never before 1970.
pub fn unix_time(clock: &Clock) -> Result<u64> {
    u64::try_from(clock.unix_timestamp).map_err(|_| ProgramError::InvalidArgument)
}

/// The tail holds the versions, then an interface's approvals or an implementation's builder pins.
pub type IndexAccount = TailAccount<VersionIndexV2>;
pub type InterfaceIndex = TailAccount<IndexOfKind<{ DocumentKind::Interface.code() }>>;
pub type ImplementationIndex = TailAccount<IndexOfKind<{ DocumentKind::Implementation.code() }>>;

/// The header of an index account that loads only when its stored kind is `KIND`.
#[repr(transparent)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct IndexOfKind<const KIND: u8>(VersionIndexV2);

impl<const KIND: u8> SlabSchema for IndexOfKind<KIND> {
    const DATA_OFFSET: usize = VersionIndexV2::DATA_OFFSET;
    const MIN_DATA_LEN: usize = VersionIndexV2::MIN_DATA_LEN;

    fn validate(view: &AccountView, data: &[u8]) -> Result<()> {
        VersionIndexV2::validate(view, data)?;
        let kind =
            data.get(Self::DATA_OFFSET..).and_then(|header| header.get(core::mem::offset_of!(VersionIndexV2, kind)));
        require!(kind == Some(&KIND), RegistryError::WrongIndexKind);

        Ok(())
    }
}

impl<const KIND: u8> anchor_lang::IdlAccountType for IndexOfKind<KIND> {}

impl<const KIND: u8> Deref for IndexOfKind<KIND> {
    type Target = VersionIndexV2;

    fn deref(&self) -> &VersionIndexV2 {
        &self.0
    }
}

impl<const KIND: u8> DerefMut for IndexOfKind<KIND> {
    fn deref_mut(&mut self) -> &mut VersionIndexV2 {
        &mut self.0
    }
}

/// The header of an index account, of one kind or of any kind.
pub trait IndexHeader: SlabSchema + Pod {
    fn index(&self) -> &VersionIndexV2;
}

impl IndexHeader for VersionIndexV2 {
    fn index(&self) -> &VersionIndexV2 {
        self
    }
}

impl<const KIND: u8> IndexHeader for IndexOfKind<KIND> {
    fn index(&self) -> &VersionIndexV2 {
        &self.0
    }
}

pub const ENTRY_LEN: usize = core::mem::size_of::<VersionEntryV1>();

/// A version index read in place.
#[derive(Clone, Copy)]
pub struct Index<'a> {
    pub header: &'a VersionIndexV2,
    pub versions: &'a [VersionEntryV1],
    pub approved: &'a [Address],
    pins: &'a [BuilderPinV1],
}

impl<'a> Index<'a> {
    pub fn of<H: IndexHeader>(account: &'a TailAccount<H>) -> Result<Self> {
        Self::new(account.index(), account.as_slice())
    }

    /// Only an implementation holds pins after its versions. Any other kind holds approvals there.
    pub fn new(header: &'a VersionIndexV2, tail: &'a [u8]) -> Result<Self> {
        let (versions, rest) = tail.split_at_checked(header.versions_len()?).ok_or(RegistryError::WrongAccount)?;
        let (approved, pins): (&[u8], &[u8]) = match header.kind == u8::from(DocumentKind::Implementation) {
            true => (&[], rest),
            false => (rest, &[]),
        };

        Ok(Self {
            header,
            versions: bytemuck::try_cast_slice(versions).map_err(|_| RegistryError::WrongAccount)?,
            approved: bytemuck::try_cast_slice(approved).map_err(|_| RegistryError::WrongAccount)?,
            pins: BuilderPinV1::parse_slice(pins).ok_or(RegistryError::WrongAccount)?,
        })
    }

    pub fn builder_pin(&self, version: &SemverV1) -> Option<BuilderPin> {
        let version = bytemuck::cast(*version);

        self.pins.iter().find(|pin| *pin.version() == version).map(BuilderPinV1::pin)
    }

    /// The position of `version`, or the position where it belongs.
    pub fn find(&self, version: &SemverV1) -> core::result::Result<usize, usize> {
        self.versions.binary_search_by(|entry| compare_versions(&entry.version, version))
    }

    /// The entry of `version`, removed or not.
    pub fn entry(&self, version: &SemverV1) -> Option<&'a VersionEntryV1> {
        self.find(version).ok().and_then(|position| self.versions.get(position))
    }

    /// The entry of `version` when the version is published and not removed.
    pub fn live_entry(&self, version: &SemverV1) -> Result<&'a VersionEntryV1> {
        let entry = self.entry(version).ok_or(RegistryError::VersionNotPublished)?;
        require!(!entry.removed.get(), RegistryError::VersionRemoved);

        Ok(entry)
    }

    /// The version that the caret range `^lowest` resolves to: the highest live version that it
    /// covers, that is not above the head, and that `cutoff` admits. An index with no head releases
    /// nothing. A range whose versions are all too young fails with `VersionTooNew`.
    /// Two binary searches bound the range, so the walk down reads only removed or too young versions.
    pub fn resolve_caret(&self, lowest: &SemverV1, cutoff: &ReleaseCutoff) -> Result<&'a VersionEntryV1> {
        let head = self.header.head().ok_or(RegistryError::InterfaceNotResolved)?;
        let start = self.versions.partition_point(|entry| compare_versions(&entry.version, lowest).is_lt());
        let end = self.versions.partition_point(|entry| {
            entry.version.major.get() <= lowest.major.get() && compare_versions(&entry.version, head).is_le()
        });
        let range = self.versions.get(start..end).unwrap_or_default();
        let mut in_range = range.iter().rev().filter(|entry| !entry.removed.get()).peekable();
        require!(in_range.peek().is_some(), RegistryError::InterfaceNotResolved);

        in_range.find(|entry| cutoff.admits_version(entry.released_at.get())).ok_or(RegistryError::VersionTooNew.into())
    }

    pub fn approves(&self, implementation_index: &Address) -> bool {
        self.find_approved(implementation_index).is_ok()
    }

    /// The position of `implementation_index` in the approved list, or the position where it belongs.
    pub fn find_approved(&self, implementation_index: &Address) -> core::result::Result<usize, usize> {
        self.approved.binary_search_by(|approved| approved.as_array().cmp(implementation_index.as_array()))
    }

    /// The approval policy of `self`, an interface's index. It approves a new version of the
    /// implementation at `implementation_index` when the policy is on, the list holds the
    /// implementation, and the new version has no worse tier than the highest approved live version.
    /// An implementation with a builder pin needs explicit approval for each new version.
    pub fn policy_approves(&self, implementation_index: &Address, implementation: &Index<'_>, tier: u8) -> bool {
        let highest_approved =
            implementation.versions.iter().rev().find(|entry| entry.approved.get() && !entry.removed.get());

        self.header.approve_new_versions.get()
            && self.approves(implementation_index)
            && implementation.pins.is_empty()
            && highest_approved.is_some_and(|entry| tier <= entry.tier)
    }

    /// The versions next to `version` in its major: the highest one below it and the lowest one
    /// above it. Fails when one of them is removed, because its document is gone. `publish` compares
    /// a new version with both, so all versions of a major, live or removed, keep one layout.
    pub fn neighbours(&self, version: &SemverV1) -> Result<Neighbours<'a>> {
        let position = self.find(version).unwrap_or_else(|position| position);
        let (below, above) = self.versions.split_at(position.min(self.versions.len()));
        let same_major = |entry: &&VersionEntryV1| entry.version.major == version.major;
        let mut above = above.iter().skip_while(|entry| compare_versions(&entry.version, version).is_eq());
        let neighbours = Neighbours { lower: below.last().filter(same_major), higher: above.next().filter(same_major) };

        let mut existing = [neighbours.lower, neighbours.higher].into_iter().flatten();
        require!(!existing.any(|entry| entry.removed.get()), RegistryError::VersionRemoved);

        Ok(neighbours)
    }
}

/// The live versions on each side of a version in its major.
#[derive(Clone, Copy)]
pub struct Neighbours<'a> {
    pub lower: Option<&'a VersionEntryV1>,
    pub higher: Option<&'a VersionEntryV1>,
}

/// Adds `entry` in version order. `payer` funds the 25 bytes that the account grows by.
pub fn insert_version(account: &mut IndexAccount, payer: &Signer, entry: VersionEntryV1) -> Result<()> {
    let position = Index::of(account)?.find(&entry.version).err().ok_or(RegistryError::AlreadyPublished)?;
    let offset = position.checked_mul(ENTRY_LEN).ok_or(ProgramError::ArithmeticOverflow)?;
    let version_count = account.version_count.get().checked_add(1).ok_or(ProgramError::ArithmeticOverflow)?;

    insert(account, offset, bytes_of(&entry), payer)?;
    account.version_count = PodU32::from(version_count);

    Ok(())
}

/// The entry of `version`, which the index lists and which is not removed.
pub fn live_entry_mut<'a, H: IndexHeader>(
    account: &'a mut TailAccount<H>,
    version: &SemverV1,
) -> Result<&'a mut VersionEntryV1> {
    let index = Index::of(account)?;
    index.live_entry(version)?;
    let position = index.find(version).map_err(|_| RegistryError::VersionNotPublished)?;

    versions_mut(account)?.get_mut(position).ok_or(RegistryError::VersionNotPublished.into())
}

/// Writes `released_at` as the release time of each version that a move of the head to `head`
/// releases: each version above the current head and at most `head`.
pub fn release_up_to(account: &mut IndexAccount, head: &SemverV1, released_at: u64) -> Result<()> {
    let previous = account.head().copied();
    let released = |version: &SemverV1| {
        compare_versions(version, head).is_le()
            && previous.is_none_or(|previous| compare_versions(version, &previous).is_gt())
    };
    let entries = versions_mut(account)?.iter_mut().filter(|entry| released(&entry.version));
    entries.for_each(|entry| entry.released_at = PodU64::from(released_at));

    Ok(())
}

/// Clears the approved bit of every version. `approve` calls it when it lists the implementation, so
/// the listing revives no earlier approval.
pub fn clear_approvals(account: &mut ImplementationIndex) -> Result<()> {
    versions_mut(account)?.iter_mut().for_each(|entry| entry.approved = PodBool::from(false));

    Ok(())
}

/// A pin stays with the version across unapproval.
pub fn push_builder_pin(account: &mut ImplementationIndex, payer: &Signer, record: BuilderPinV1) -> Result<()> {
    let pinned = Index::of(account)?.pins.iter().any(|pin| pin.version() == record.version());
    require!(!pinned, RegistryError::BuilderPinExists);

    insert(account, account.len(), bytes_of(&record), payer)
}

/// Inserts an implementation index into an interface's approved list at its sorted place. `payer`
/// funds 32 bytes.
pub fn push_approved(account: &mut InterfaceIndex, payer: &Signer, implementation_index: &Address) -> Result<()> {
    let position =
        Index::of(account)?.find_approved(implementation_index).err().ok_or(RegistryError::AlreadyApproved)?;

    insert(account, approved_offset(account, position)?, implementation_index.as_ref(), payer)
}

/// Takes `implementation_index` out of the approved list. The rent of the 32 bytes goes to
/// `recipient`.
pub fn remove_approved(
    account: &mut InterfaceIndex,
    recipient: &AddressOnly,
    implementation_index: &Address,
) -> Result<()> {
    let position = Index::of(account)?.find_approved(implementation_index).map_err(|_| RegistryError::NotApproved)?;

    remove(account, approved_offset(account, position)?, ADDRESS_LEN, *recipient.account())
}

const ADDRESS_LEN: usize = core::mem::size_of::<Address>();

fn approved_offset(account: &InterfaceIndex, position: usize) -> Result<usize> {
    let approved_len = position.checked_mul(ADDRESS_LEN).ok_or(ProgramError::ArithmeticOverflow)?;

    account.versions_len()?.checked_add(approved_len).ok_or(ProgramError::ArithmeticOverflow)
}

fn versions_mut<H: IndexHeader>(account: &mut TailAccount<H>) -> Result<&mut [VersionEntryV1]> {
    let versions_len = account.index().versions_len()?;

    account
        .as_mut_slice()
        .get_mut(..versions_len)
        .and_then(|versions| bytemuck::try_cast_slice_mut(versions).ok())
        .ok_or(RegistryError::WrongAccount.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tail::tail_offset;
    use crate::state::{semver, spec_address};

    const HEADER_LEN: usize = core::mem::size_of::<VersionIndexV2>();

    fn parse(bytes: &[u8]) -> Result<Index<'_>> {
        let (header, tail) = bytes.split_at(HEADER_LEN);

        Index::new(bytemuck::from_bytes(header), tail)
    }

    #[test]
    fn layouts_are_pinned() {
        assert_eq!(core::mem::size_of::<VersionIndexV2>(), 215);
        assert_eq!(ENTRY_LEN, 25);
        assert_eq!(core::mem::offset_of!(VersionEntryV1, released_at), 17);
        assert_eq!(tail_offset::<VersionIndexV2>(), 227);
    }

    fn entry(minor: u16, approved: bool) -> VersionEntryV1 {
        VersionEntryV1 {
            version: crate::state::semver(1, minor, 0),
            publish_slot: PodU64::from(9),
            approved: PodBool::from(approved),
            removed: PodBool::from(false),
            tier: 1,
            released_at: PodU64::from(9),
        }
    }

    fn index_bytes(versions: &[VersionEntryV1], approved: &[Address]) -> Vec<u8> {
        let version_count = PodU32::from(u32::try_from(versions.len()).unwrap());
        let header = VersionIndexV2 { version_count, ..VersionIndexV2::zeroed() };

        [bytes_of(&header), bytemuck::cast_slice(versions), bytemuck::cast_slice(approved)].concat()
    }

    #[test]
    fn reads_both_lists_in_place() {
        let approved = [Address::new_from_array([4; 32])];
        let bytes = index_bytes(&[entry(0, true), entry(2, false)], &approved);
        let index = parse(&bytes).unwrap();

        assert_eq!(index.versions.len(), 2);
        assert_eq!(index.find(&crate::state::semver(1, 2, 0)), Ok(1));
        assert_eq!(index.find(&crate::state::semver(1, 1, 0)), Err(1));
        assert!(index.entry(&crate::state::semver(1, 0, 0)).unwrap().approved.get());
        assert!(index.approves(&approved[0]));
    }

    #[test]
    fn finds_an_approval_by_binary_search() {
        let approved = [2, 5, 9].map(|byte| Address::new_from_array([byte; 32]));
        let bytes = index_bytes(&[entry(0, true)], &approved);
        let index = parse(&bytes).unwrap();

        assert_eq!(index.find_approved(&approved[1]), Ok(1));
        assert_eq!(index.find_approved(&Address::new_from_array([1; 32])), Err(0));
        assert_eq!(index.find_approved(&Address::new_from_array([7; 32])), Err(2));
        assert!(!index.approves(&Address::new_from_array([10; 32])));
    }

    fn interface_bytes(policy: bool, approved: &[Address]) -> Vec<u8> {
        let mut bytes = index_bytes(&[], approved);
        let header: &mut VersionIndexV2 = bytemuck::from_bytes_mut(&mut bytes[..HEADER_LEN]);
        header.approve_new_versions = PodBool::from(policy);

        bytes
    }

    fn tiered(minor: u16, approved: bool, removed: bool, tier: u8) -> VersionEntryV1 {
        VersionEntryV1 { removed: PodBool::from(removed), tier, ..entry(minor, approved) }
    }

    /// `publish` and the publish builder's text both read this rule, so the text says "approved"
    /// exactly when `publish` stores the version approved.
    #[test]
    fn the_policy_approves_only_a_listed_implementation_at_a_tier_no_worse() {
        let listed = Address::new_from_array([4; 32]);
        let approved_at_1 = index_bytes(&[tiered(0, true, false, 1)], &[]);
        let removed_at_2 = index_bytes(&[tiered(0, true, false, 1), tiered(1, true, true, 2)], &[]);
        let unapproved = index_bytes(&[tiered(0, false, false, 1)], &[]);
        let cases = [
            (true, &[listed][..], &approved_at_1, 1, true),
            (true, &[listed], &approved_at_1, 0, true),
            (false, &[listed], &approved_at_1, 1, false),
            (true, &[], &approved_at_1, 1, false),
            (true, &[listed], &approved_at_1, 2, false),
            (true, &[listed], &unapproved, 1, false),
            (true, &[listed], &removed_at_2, 2, false),
        ];

        for (policy, list, implementation, tier, expected) in cases {
            let interface = interface_bytes(policy, list);
            let interface = parse(&interface).unwrap();
            let implementation = parse(implementation).unwrap();

            assert_eq!(interface.policy_approves(&listed, &implementation, tier), expected, "{policy} {tier}");
        }
    }

    #[test]
    fn a_pinned_version_requires_explicit_approval_of_its_successor() {
        let listed = Address::new_from_array([4; 32]);
        let unpinned = tiered(0, true, false, 1);
        let version = tiered(1, false, false, 1);
        let pin = BuilderPin { program: spec_address(&listed), deployment_slot: 17 };
        let mut bytes = index_bytes(&[unpinned, version], &[]);
        let header: &mut VersionIndexV2 = bytemuck::from_bytes_mut(&mut bytes[..HEADER_LEN]);
        header.kind = DocumentKind::Implementation.into();
        let record = BuilderPinV1::new(bytemuck::cast(version.version), pin);
        bytes.extend_from_slice(bytes_of(&record));

        let implementation = parse(&bytes).unwrap();
        let interface = interface_bytes(true, &[listed]);
        let interface = parse(&interface).unwrap();
        assert_eq!(implementation.builder_pin(&version.version), Some(pin));
        assert!(!interface.policy_approves(&listed, &implementation, 1));
    }

    fn released(version: SemverV1, released_at: u64, removed: bool) -> VersionEntryV1 {
        VersionEntryV1 {
            version,
            released_at: PodU64::from(released_at),
            removed: PodBool::from(removed),
            ..entry(0, false)
        }
    }

    /// One case of `fixtures/registry/version_resolution.rs`, which the planner's tests also read.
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

    const CASES: &[Case] = &include!("../../../../../fixtures/registry/version_resolution.rs");

    impl Case {
        fn resolved(&self) -> Result<[u16; 3]> {
            let versions: Vec<_> = self
                .versions
                .iter()
                .map(|&(major, minor, patch, at, removed)| released(semver(major, minor, patch), at, removed))
                .collect();
            let mut bytes = index_bytes(&versions, &[]);
            let header: &mut VersionIndexV2 = bytemuck::from_bytes_mut(&mut bytes[..HEADER_LEN]);
            header.has_head = PodBool::from(self.head.is_some());
            header.head = self.head.map_or_else(SemverV1::default, |(major, minor, patch)| semver(major, minor, patch));
            let index = parse(&bytes)?;
            let cutoff = self.age.map_or(ReleaseCutoff::NONE, |(minimum, now)| versions_at(minimum, now));
            let version = index.resolve_caret(&semver(1, 0, 0), &cutoff)?.version;

            Ok([version.major.get(), version.minor.get(), version.patch.get()])
        }
    }

    /// `^1.0.0` resolves to the newest live version up to the head that the cutoff admits.
    #[test]
    fn a_range_resolves_to_the_newest_version_that_is_old_enough() {
        for case in CASES {
            let expected = match case.expected {
                Resolves((major, minor, patch)) => Ok([major, minor, patch]),
                NotResolved => Err(Error::from(RegistryError::InterfaceNotResolved).to_string()),
                TooNew => Err(Error::from(RegistryError::VersionTooNew).to_string()),
            };

            assert_eq!(case.resolved().map_err(|error| error.to_string()), expected);
        }
    }

    /// The walk over every version that `resolve_caret` replaced, which the tests compare with.
    fn resolved_by_walk<'a>(
        index: &Index<'a>,
        lowest: &SemverV1,
        cutoff: &ReleaseCutoff,
    ) -> Result<&'a VersionEntryV1> {
        let head = index.header.head().ok_or(RegistryError::InterfaceNotResolved)?;
        let released = |entry: &&VersionEntryV1| {
            let version = &entry.version;

            !entry.removed.get()
                && version.major == lowest.major
                && compare_versions(version, lowest).is_ge()
                && compare_versions(version, head).is_le()
        };
        let mut in_range = index.versions.iter().rev().filter(released).peekable();
        require!(in_range.peek().is_some(), RegistryError::InterfaceNotResolved);

        in_range.find(|entry| cutoff.admits_version(entry.released_at.get())).ok_or(RegistryError::VersionTooNew.into())
    }

    type Resolution = core::result::Result<[u16; 3], String>;

    fn numbers(entry: &VersionEntryV1) -> [u16; 3] {
        [entry.version.major.get(), entry.version.minor.get(), entry.version.patch.get()]
    }

    fn resolution(index: &Index<'_>, lowest: &SemverV1, cutoff: &ReleaseCutoff) -> Resolution {
        index.resolve_caret(lowest, cutoff).map(numbers).map_err(|error| error.to_string())
    }

    fn walked(index: &Index<'_>, lowest: &SemverV1, cutoff: &ReleaseCutoff) -> Resolution {
        resolved_by_walk(index, lowest, cutoff).map(numbers).map_err(|error| error.to_string())
    }

    fn headed(versions: &[VersionEntryV1], head: SemverV1) -> Vec<u8> {
        let mut bytes = index_bytes(versions, &[]);
        let header: &mut VersionIndexV2 = bytemuck::from_bytes_mut(&mut bytes[..HEADER_LEN]);
        header.has_head = PodBool::from(true);
        header.head = head;

        bytes
    }

    /// Many versions of a higher major, and many versions that are too young, above the version that
    /// resolves.
    #[test]
    fn a_range_skips_higher_majors_and_young_versions() {
        let old = (0..10).map(|patch| released(semver(1, 0, patch), 0, false));
        let young = (10..200).map(|patch| released(semver(1, 0, patch), 90, false));
        let higher = (0..300).map(|patch| released(semver(2, 0, patch), 0, false));
        let versions: Vec<_> = old.chain(young).chain(higher).collect();
        let bytes = headed(&versions, semver(2, 0, 299));
        let index = parse(&bytes).unwrap();
        let cutoff = versions_at(50, 100);

        for (lowest, cutoff) in
            [(semver(1, 0, 0), cutoff), (semver(1, 0, 0), ReleaseCutoff::NONE), (semver(2, 0, 7), cutoff)]
        {
            assert_eq!(resolution(&index, &lowest, &cutoff), walked(&index, &lowest, &cutoff));
        }

        assert_eq!(resolution(&index, &semver(1, 0, 0), &cutoff), Ok([1, 0, 9]));
        assert_eq!(resolution(&index, &semver(1, 0, 0), &ReleaseCutoff::NONE), Ok([1, 0, 199]));
        assert_eq!(resolution(&index, &semver(1, 0, 10), &cutoff).map_err(|_| ()), Err(()));
    }

    proptest::proptest! {
        /// The binary searches resolve every range as the walk over every version did.
        #[test]
        fn a_range_resolves_as_the_walk_over_every_version(
            stored in proptest::collection::btree_map((1u16..4, 0u16..4, 0u16..3), (0u64..120, proptest::bool::weighted(0.2)), 0..24),
            head in (1u16..4, 0u16..4, 0u16..3),
            has_head in proptest::bool::weighted(0.9),
            lowest in (1u16..4, 0u16..4, 0u16..3),
            minimum in 0u64..80,
        ) {
            let versions: Vec<_> = stored
                .iter()
                .map(|(&(major, minor, patch), &(at, removed))| released(semver(major, minor, patch), at, removed))
                .collect();
            let mut bytes = headed(&versions, semver(head.0, head.1, head.2));
            let header: &mut VersionIndexV2 = bytemuck::from_bytes_mut(&mut bytes[..HEADER_LEN]);
            header.has_head = PodBool::from(has_head);
            let index = parse(&bytes).unwrap();
            let lowest = semver(lowest.0, lowest.1, lowest.2);
            let cutoff = versions_at(minimum, 100);

            proptest::prop_assert_eq!(resolution(&index, &lowest, &cutoff), walked(&index, &lowest, &cutoff));
        }
    }

    fn versions_at(version_seconds: u64, now: u64) -> ReleaseCutoff {
        ReleaseCutoff { versions_from: young_from(version_seconds, now), deploys_from: NO_CUTOFF }
    }

    #[test]
    fn a_cutoff_covers_a_shorter_minimum_at_the_same_clock() {
        let [short, long] = [versions_at(10, 100), versions_at(50, 100)];

        assert!(long.covers(short) && long.covers(long) && !short.covers(long));
        assert!(long.covers(ReleaseCutoff::NONE) && !ReleaseCutoff::NONE.covers(short));
        assert!(long.admits_version(50) && !long.admits_version(51) && short.admits_version(90));
        assert!(ReleaseCutoff::NONE.admits_version(u64::MAX) && !versions_at(1, 0).admits_version(0));

        let builders = ReleaseCutoff { deploys_from: young_from(50, 100), ..ReleaseCutoff::NONE };
        assert!(builders.checks_deploys() && !long.checks_deploys() && !builders.covers(long));
        assert!(builders.admits_deploy(50) && !builders.admits_deploy(51) && builders.admits_version(u64::MAX));
    }

    #[test]
    fn refuses_lists_that_the_counts_do_not_give() {
        let mut bytes = index_bytes(&[entry(0, true)], &[]);
        bytes.push(0);

        assert!(parse(&bytes).is_err());
        assert!(parse(&bytes[..HEADER_LEN]).is_err());
    }
}
