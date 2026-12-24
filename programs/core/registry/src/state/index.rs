//! `VersionIndexV1`: the authorities, the head, and the versions of one interface or
//! implementation. The versions follow the fixed part in version order. An interface index adds
//! its approved implementation addresses. An implementation index can add builder pins.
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
use crate::state::tail::{insert, shrink, TailAccount};
use crate::state::version::version_id;
use crate::state::wire::{PodBool, PodU32, PodU64, SemverV1};

#[account]
pub struct VersionIndexV1 {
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

impl VersionIndexV1 {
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
    /// The slot from which the version's age counts: its publish, its approval, or the head move
    /// that released it, whichever came last.
    pub released_slot: PodU64,
}

/// The governing scope's minimum version age at the current slot: a version or a deploy released
/// at `young_from` or later is too young. A zero minimum admits every release, and reads no clock.
#[derive(Clone, Copy)]
pub struct ReleaseCutoff {
    young_from: u64,
}

impl ReleaseCutoff {
    pub const NONE: Self = Self { young_from: u64::MAX };

    pub fn of(minimum_slots: u64) -> Result<Self> {
        match minimum_slots {
            0 => Ok(Self::NONE),
            minimum => Ok(Self::at(minimum, Clock::get()?.slot)),
        }
    }

    /// Before slot `minimum_slots`, no release is old enough.
    fn at(minimum_slots: u64, now: u64) -> Self {
        let young_from = now.checked_sub(minimum_slots).map_or(0, |old_enough| old_enough.saturating_add(1));

        Self { young_from }
    }

    pub fn admits(self, released_slot: u64) -> bool {
        self.is_none() || released_slot < self.young_from
    }

    /// Whether every release that `other` refuses, this cutoff refuses too.
    pub fn covers(self, other: Self) -> bool {
        self.young_from <= other.young_from
    }

    pub fn is_none(self) -> bool {
        self.young_from == u64::MAX
    }
}

/// The tail holds the versions, then an interface's approvals or an implementation's builder pins.
pub type IndexAccount = TailAccount<VersionIndexV1>;
pub type InterfaceIndex = TailAccount<IndexOfKind<{ DocumentKind::Interface.code() }>>;
pub type ImplementationIndex = TailAccount<IndexOfKind<{ DocumentKind::Implementation.code() }>>;

/// The header of an index account that loads only when its stored kind is `KIND`.
#[repr(transparent)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct IndexOfKind<const KIND: u8>(VersionIndexV1);

impl<const KIND: u8> SlabSchema for IndexOfKind<KIND> {
    const DATA_OFFSET: usize = VersionIndexV1::DATA_OFFSET;
    const MIN_DATA_LEN: usize = VersionIndexV1::MIN_DATA_LEN;

    fn validate(view: &AccountView, data: &[u8]) -> Result<()> {
        VersionIndexV1::validate(view, data)?;
        let kind =
            data.get(Self::DATA_OFFSET..).and_then(|header| header.get(core::mem::offset_of!(VersionIndexV1, kind)));
        require!(kind == Some(&KIND), RegistryError::WrongIndexKind);

        Ok(())
    }
}

impl<const KIND: u8> anchor_lang::IdlAccountType for IndexOfKind<KIND> {}

impl<const KIND: u8> Deref for IndexOfKind<KIND> {
    type Target = VersionIndexV1;

    fn deref(&self) -> &VersionIndexV1 {
        &self.0
    }
}

impl<const KIND: u8> DerefMut for IndexOfKind<KIND> {
    fn deref_mut(&mut self) -> &mut VersionIndexV1 {
        &mut self.0
    }
}

/// The header of an index account, of one kind or of any kind.
pub trait IndexHeader: SlabSchema + Pod {
    fn index(&self) -> &VersionIndexV1;
}

impl IndexHeader for VersionIndexV1 {
    fn index(&self) -> &VersionIndexV1 {
        self
    }
}

impl<const KIND: u8> IndexHeader for IndexOfKind<KIND> {
    fn index(&self) -> &VersionIndexV1 {
        &self.0
    }
}

pub const ENTRY_LEN: usize = core::mem::size_of::<VersionEntryV1>();

/// A version index read in place.
#[derive(Clone, Copy)]
pub struct Index<'a> {
    pub header: &'a VersionIndexV1,
    pub versions: &'a [VersionEntryV1],
    pub approved: &'a [Address],
    pins: &'a [BuilderPinV1],
}

impl<'a> Index<'a> {
    pub fn of<H: IndexHeader>(account: &'a TailAccount<H>) -> Result<Self> {
        Self::new(account.index(), account.as_slice())
    }

    /// Only an implementation holds pins after its versions. Any other kind holds approvals there.
    pub fn new(header: &'a VersionIndexV1, tail: &'a [u8]) -> Result<Self> {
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
    pub fn resolve_caret(&self, lowest: &SemverV1, cutoff: ReleaseCutoff) -> Result<&'a VersionEntryV1> {
        let head = self.header.head().ok_or(RegistryError::InterfaceNotResolved)?;
        let released = |entry: &&VersionEntryV1| {
            let version = &entry.version;

            !entry.removed.get()
                && version.major == lowest.major
                && compare_versions(version, lowest).is_ge()
                && compare_versions(version, head).is_le()
        };
        let mut in_range = self.versions.iter().rev().filter(released).peekable();
        require!(in_range.peek().is_some(), RegistryError::InterfaceNotResolved);

        in_range.find(|entry| cutoff.admits(entry.released_slot.get())).ok_or(RegistryError::VersionTooNew.into())
    }

    pub fn approves(&self, implementation_index: &Address) -> bool {
        self.approved.contains(implementation_index)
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

/// Writes `slot` as the release slot of each version that a move of the head to `head` releases:
/// each version above the current head and at most `head`.
pub fn release_up_to(account: &mut IndexAccount, head: &SemverV1, slot: u64) -> Result<()> {
    let previous = account.head().copied();
    let released = |version: &SemverV1| {
        compare_versions(version, head).is_le()
            && previous.is_none_or(|previous| compare_versions(version, &previous).is_gt())
    };
    let entries = versions_mut(account)?.iter_mut().filter(|entry| released(&entry.version));
    entries.for_each(|entry| entry.released_slot = PodU64::from(slot));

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

/// Appends an implementation index to an interface's approved list. `payer` funds 32 bytes.
pub fn push_approved(account: &mut InterfaceIndex, payer: &Signer, implementation_index: &Address) -> Result<()> {
    require!(!Index::of(account)?.approves(implementation_index), RegistryError::AlreadyApproved);

    insert(account, account.len(), implementation_index.as_ref(), payer)
}

/// Moves the last approved address into the place of `implementation_index`. The rent of the 32
/// bytes goes to `recipient`.
pub fn remove_approved(
    account: &mut InterfaceIndex,
    recipient: &AddressOnly,
    implementation_index: &Address,
) -> Result<()> {
    let versions_len = account.versions_len()?;
    let approved: &mut [Address] = account
        .as_mut_slice()
        .get_mut(versions_len..)
        .and_then(|approved| bytemuck::try_cast_slice_mut(approved).ok())
        .ok_or(RegistryError::WrongAccount)?;
    let last = *approved.last().ok_or(RegistryError::NotApproved)?;
    *approved.iter_mut().find(|approved| *approved == implementation_index).ok_or(RegistryError::NotApproved)? = last;

    shrink(account, core::mem::size_of::<Address>(), recipient)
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

    const HEADER_LEN: usize = core::mem::size_of::<VersionIndexV1>();

    fn parse(bytes: &[u8]) -> Result<Index<'_>> {
        let (header, tail) = bytes.split_at(HEADER_LEN);

        Index::new(bytemuck::from_bytes(header), tail)
    }

    #[test]
    fn layouts_are_pinned() {
        assert_eq!(core::mem::size_of::<VersionIndexV1>(), 215);
        assert_eq!(ENTRY_LEN, 25);
        assert_eq!(core::mem::offset_of!(VersionEntryV1, released_slot), 17);
        assert_eq!(tail_offset::<VersionIndexV1>(), 227);
    }

    fn entry(minor: u16, approved: bool) -> VersionEntryV1 {
        VersionEntryV1 {
            version: crate::state::semver(1, minor, 0),
            publish_slot: PodU64::from(9),
            approved: PodBool::from(approved),
            removed: PodBool::from(false),
            tier: 1,
            released_slot: PodU64::from(9),
        }
    }

    fn index_bytes(versions: &[VersionEntryV1], approved: &[Address]) -> Vec<u8> {
        let version_count = PodU32::from(u32::try_from(versions.len()).unwrap());
        let header = VersionIndexV1 { version_count, ..VersionIndexV1::zeroed() };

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

    fn interface_bytes(policy: bool, approved: &[Address]) -> Vec<u8> {
        let mut bytes = index_bytes(&[], approved);
        let header: &mut VersionIndexV1 = bytemuck::from_bytes_mut(&mut bytes[..HEADER_LEN]);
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
        let header: &mut VersionIndexV1 = bytemuck::from_bytes_mut(&mut bytes[..HEADER_LEN]);
        header.kind = DocumentKind::Implementation.into();
        let record = BuilderPinV1::new(bytemuck::cast(version.version), pin);
        bytes.extend_from_slice(bytes_of(&record));

        let implementation = parse(&bytes).unwrap();
        let interface = interface_bytes(true, &[listed]);
        let interface = parse(&interface).unwrap();
        assert_eq!(implementation.builder_pin(&version.version), Some(pin));
        assert!(!interface.policy_approves(&listed, &implementation, 1));
    }

    fn released(version: SemverV1, slot: u64, removed: bool) -> VersionEntryV1 {
        VersionEntryV1 {
            version,
            released_slot: PodU64::from(slot),
            removed: PodBool::from(removed),
            ..entry(0, false)
        }
    }

    /// An index of `versions` under `head`, and the version that `^1.0.0` resolves to under `cutoff`.
    struct Resolution<'v> {
        versions: &'v [VersionEntryV1],
        head: Option<SemverV1>,
        cutoff: ReleaseCutoff,
        expected: Result<SemverV1>,
    }

    impl Resolution<'_> {
        fn resolved(&self) -> Result<SemverV1> {
            let mut bytes = index_bytes(self.versions, &[]);
            let header: &mut VersionIndexV1 = bytemuck::from_bytes_mut(&mut bytes[..HEADER_LEN]);
            header.has_head = PodBool::from(self.head.is_some());
            header.head = self.head.unwrap_or_default();
            let index = parse(&bytes)?;

            index.resolve_caret(&semver(1, 0, 0), self.cutoff).map(|entry| entry.version)
        }
    }

    /// `^1.0.0` resolves to the newest live version up to the head that the cutoff admits. A
    /// minimum of 50 at slot 100 admits a release at slot 50 or before.
    #[test]
    fn a_range_resolves_to_the_newest_version_that_is_old_enough() {
        let [v100, v110, v120, v200] = [semver(1, 0, 0), semver(1, 1, 0), semver(1, 2, 0), semver(2, 0, 0)];
        let at_100 = ReleaseCutoff::at(50, 100);
        let two = [released(v100, 0, false), released(v110, 60, false)];
        let three = [released(v100, 0, false), released(v110, 40, false), released(v120, 60, false)];
        let young = [released(v100, 60, false), released(v110, 70, false)];
        let removed = [released(v100, 0, false), released(v110, 0, true)];
        let other_major = [released(v100, 60, false), released(v200, 0, false)];
        let case = |versions, head, cutoff, expected| Resolution { versions, head, cutoff, expected };
        let not_resolved = || Err(RegistryError::InterfaceNotResolved.into());
        let too_new = || Err(RegistryError::VersionTooNew.into());
        let cases = [
            case(&two, Some(v110), ReleaseCutoff::NONE, Ok(v110)),
            case(&two, Some(v110), at_100, Ok(v100)),
            case(&two, Some(v110), ReleaseCutoff::at(40, 100), Ok(v110)),
            case(&two, Some(v100), ReleaseCutoff::NONE, Ok(v100)),
            case(&two, None, ReleaseCutoff::NONE, not_resolved()),
            case(&two, Some(v110), ReleaseCutoff::at(50, 10), too_new()),
            case(&three, Some(v120), at_100, Ok(v110)),
            case(&young, Some(v110), at_100, too_new()),
            case(&removed, Some(v110), ReleaseCutoff::NONE, Ok(v100)),
            case(&removed[1..], Some(v110), ReleaseCutoff::NONE, not_resolved()),
            case(&other_major, Some(v200), at_100, too_new()),
        ];

        // The IDL build's `SemverV1` has no `Debug`, so the versions compare as their parts.
        let parts = |version: SemverV1| [version.major.get(), version.minor.get(), version.patch.get()];
        for resolution in cases {
            let expected = resolution.expected.as_ref().copied().map(parts).map_err(ToString::to_string);

            assert_eq!(resolution.resolved().map(parts).map_err(|error| error.to_string()), expected);
        }
    }

    #[test]
    fn a_cutoff_covers_a_shorter_minimum_at_the_same_slot() {
        let [short, long] = [ReleaseCutoff::at(10, 100), ReleaseCutoff::at(50, 100)];

        assert!(long.covers(short) && long.covers(long) && !short.covers(long));
        assert!(long.covers(ReleaseCutoff::NONE) && !ReleaseCutoff::NONE.covers(short));
        assert!(long.admits(50) && !long.admits(51) && short.admits(90) && !short.admits(91));
        assert!(ReleaseCutoff::NONE.admits(u64::MAX) && !ReleaseCutoff::at(1, 0).admits(0));
    }

    #[test]
    fn refuses_lists_that_the_counts_do_not_give() {
        let mut bytes = index_bytes(&[entry(0, true)], &[]);
        bytes.push(0);

        assert!(parse(&bytes).is_err());
        assert!(parse(&bytes[..HEADER_LEN]).is_err());
    }
}
