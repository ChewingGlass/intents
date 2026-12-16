//! `VersionIndexV1`: the authorities, the head, and the versions of one interface or
//! implementation. The versions follow the fixed part in version order. An interface index adds
//! its approved implementation addresses. An implementation index can add builder pins.
//!
//! An entry stays when its version is removed, marked `removed`, so the index refuses to publish that
//! version again. Otherwise a removed version could come back with other bytes under the same id.

use anchor_lang::prelude::*;
use bytemuck::{bytes_of, Pod, Zeroable};
use intents_spec::account_fixed;
use intents_spec::builder_pin::{BuilderPin, BuilderPinV1};
use intents_spec::wire::DocumentKind;
use pinocchio::account::{Ref, RefMut};

use crate::error::RegistryError;
use crate::state::organization::OrganizationV1;
use crate::state::validated::{Layout, Validated};
use crate::state::wire::{PodBool, PodU32, PodU64, SemverV1};
use crate::state::{compare_versions, owned_data, owned_fixed_mut};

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
    pub approved_count: PodU32,
    /// A deprecated document still plans. Readers warn its callers and name the replacement.
    pub deprecated: PodBool,
    /// The index of the document that replaces this one, of the same kind, or zero.
    pub replaced_by: Address,
    /// The Unix time after which the publisher stops supporting the document, or zero.
    pub end_of_life: PodU64,
    /// Set by the definition pause authority. While it holds, no intent that uses the document begins.
    pub paused: PodBool,
}

impl VersionIndexV1 {
    /// A new index of `kind`. Every other field starts at zero.
    pub fn new(kind: DocumentKind, organization: Address, name_hash: [u8; 32], update_authority: Address) -> Self {
        Self { kind: kind.into(), organization, name_hash, update_authority, ..Self::zeroed() }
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
}

/// The discriminator and the fixed part.
pub const FIXED_LEN: usize = 8 + core::mem::size_of::<VersionIndexV1>();
pub const ENTRY_LEN: usize = core::mem::size_of::<VersionEntryV1>();
const APPROVED_LEN: usize = core::mem::size_of::<Address>();

/// A version index read in place.
#[derive(Clone, Copy)]
pub struct Index<'a> {
    pub header: &'a VersionIndexV1,
    pub versions: &'a [VersionEntryV1],
    pub approved: &'a [Address],
    pins: &'a [BuilderPinV1],
}

impl<'a> Index<'a> {
    /// The counts delimit the versions and approvals. An implementation can hold pins after them.
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let header: &VersionIndexV1 = account_fixed(data).ok_or(RegistryError::WrongAccount)?;
        let versions_end = approved_offset(header.version_count.get(), 0)?;
        let end = approved_offset(header.version_count.get(), header.approved_count.get())?;

        let versions = data.get(FIXED_LEN..versions_end).ok_or(RegistryError::WrongAccount)?;
        let approved = data.get(versions_end..end).ok_or(RegistryError::WrongAccount)?;
        let pins = data.get(end..).ok_or(RegistryError::WrongAccount)?;
        require!(pins.is_empty() || header.kind == u8::from(DocumentKind::Implementation), RegistryError::WrongAccount);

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

    pub fn kind(&self) -> Result<DocumentKind> {
        DocumentKind::try_from(self.header.kind).map_err(|_| RegistryError::WrongAccount.into())
    }

    pub fn require_kind(&self, kind: DocumentKind) -> Result<()> {
        require!(self.kind()? == kind, RegistryError::WrongIndexKind);

        Ok(())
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
    /// covers and that is not above the head. An index with no head releases nothing.
    pub fn resolve_caret(&self, lowest: &SemverV1) -> Option<&'a VersionEntryV1> {
        let head = self.header.has_head.get().then_some(&self.header.head)?;
        let released = |entry: &&VersionEntryV1| {
            let version = &entry.version;

            !entry.removed.get()
                && version.major == lowest.major
                && compare_versions(version, lowest).is_ge()
                && compare_versions(version, head).is_le()
        };

        self.versions.iter().rev().find(released)
    }

    pub fn approves(&self, implementation_index: &Address) -> bool {
        self.approved.contains(implementation_index)
    }

    /// The approval policy of `self`, an interface's index. It approves a new version of the
    /// implementation at `implementation_index` when the policy is on, the list holds the
    /// implementation, and the new version has no worse tier than the highest approved live version.
    /// An implementation with a builder pin needs explicit approval for each new version.
    /// A flow's tier depends on other documents, so a flow has no `tier` and the policy never
    /// approves it.
    pub fn policy_approves(
        &self,
        implementation_index: &Address,
        implementation: &Index<'_>,
        tier: Option<u8>,
    ) -> bool {
        let highest_approved =
            implementation.versions.iter().rev().find(|entry| entry.approved.get() && !entry.removed.get());

        self.header.approve_new_versions.get()
            && self.approves(implementation_index)
            && implementation.pins.is_empty()
            && tier.zip(highest_approved).is_some_and(|(tier, entry)| tier <= entry.tier)
    }

    /// The live versions next to `version` in its major: the highest one below it and the lowest
    /// one above it. A removed version has no account, and nothing binds to it.
    pub fn neighbours(&self, version: &SemverV1) -> Neighbours<'a> {
        let position = self.find(version).unwrap_or_else(|position| position);
        let (below, above) = self.versions.split_at(position.min(self.versions.len()));
        let live = |entry: &&VersionEntryV1| entry.version.major == version.major && !entry.removed.get();
        let above = above.iter().skip_while(|entry| compare_versions(&entry.version, version).is_eq());

        Neighbours { lower: below.iter().rev().find(live), higher: above.into_iter().find(live) }
    }
}

/// The live versions on each side of a version in its major.
#[derive(Clone, Copy)]
pub struct Neighbours<'a> {
    pub lower: Option<&'a VersionEntryV1>,
    pub higher: Option<&'a VersionEntryV1>,
}

pub fn load(view: &AccountView) -> Result<Ref<'_, [u8]>> {
    owned_data(view, VersionIndexV1::DISCRIMINATOR)
}

impl Layout for VersionIndexV1 {
    fn check(data: &[u8]) -> Result<()> {
        Index::parse(data).map(drop)
    }
}

pub type IndexAccount = Validated<VersionIndexV1>;
pub type InterfaceIndex = Validated<InterfaceIndexV1>;
pub type ImplementationIndex = Validated<ImplementationIndexV1>;

/// A `VersionIndexV1` that loads only when its kind is `DocumentKind::Interface`.
pub struct InterfaceIndexV1;

/// A `VersionIndexV1` that loads only when its kind is `DocumentKind::Implementation`.
pub struct ImplementationIndexV1;

/// The layouts that a version index loads as. Each one reads the same bytes.
pub trait IndexLayout: Layout {}

impl IndexLayout for VersionIndexV1 {}

macro_rules! index_of_kind {
    ($($layout:ty => $kind:expr),*) => {$(
        impl Discriminator for $layout {
            const DISCRIMINATOR: &'static [u8] = VersionIndexV1::DISCRIMINATOR;
        }

        impl Layout for $layout {
            fn check(data: &[u8]) -> Result<()> {
                require!(Index::parse(data)?.kind()? == $kind, RegistryError::WrongIndexKind);

                Ok(())
            }
        }

        impl IndexLayout for $layout {}
    )*};
}

index_of_kind!(InterfaceIndexV1 => DocumentKind::Interface, ImplementationIndexV1 => DocumentKind::Implementation);

impl<T: IndexLayout> Validated<T> {
    /// The fixed part, for one read.
    pub fn header(&self) -> Result<Ref<'_, VersionIndexV1>> {
        Ref::try_map(self.data()?, |data| account_fixed(data).ok_or(())).map_err(|_| RegistryError::WrongAccount.into())
    }

    pub fn kind(&self) -> Result<DocumentKind> {
        DocumentKind::try_from(self.header()?.kind).map_err(|_| RegistryError::WrongAccount.into())
    }

    /// `organization` must be the index's own. It resolves a stored `Address::default()`.
    pub fn update_authority(&self, organization: &OrganizationV1) -> Result<Address> {
        Ok(*organization.resolve(&self.header()?.update_authority))
    }

    /// `organization` must be the index's own. It resolves a stored `Address::default()`.
    pub fn approve_authority(&self, organization: &OrganizationV1) -> Result<Address> {
        Ok(*organization.resolve(&self.header()?.approve_authority))
    }
}

/// The fixed part, after the same checks as `Index::parse`.
pub fn header_mut(view: &mut AccountView) -> Result<RefMut<'_, VersionIndexV1>> {
    Index::parse(&load(view)?)?;

    header_during_change(view)
}

/// Adds `entry` in version order. `payer` funds the 17 bytes that the account grows by.
pub fn insert_version(view: &mut AccountView, payer: &AccountView, entry: VersionEntryV1) -> Result<()> {
    let placement = {
        let data = load(view)?;
        let index = Index::parse(&data)?;
        let position = index.find(&entry.version).err().ok_or(RegistryError::AlreadyPublished)?;

        Placement { position, len: data.len() }
    };

    let grown = placement.len.checked_add(ENTRY_LEN).ok_or(ProgramError::ArithmeticOverflow)?;
    anchor_lang::realloc_account(view, grown, payer, true)?;

    let start = entry_offset(placement.position)?;
    let mut data = view.try_borrow_mut()?;
    data.get_mut(start..grown).ok_or(RegistryError::WrongAccount)?.rotate_right(ENTRY_LEN);
    data.get_mut(start..)
        .and_then(|rest| rest.get_mut(..ENTRY_LEN))
        .ok_or(RegistryError::WrongAccount)?
        .copy_from_slice(bytes_of(&entry));

    drop(data);

    let mut header = header_during_change(view)?;
    header.version_count = add(header.version_count, 1)?;

    Ok(())
}

/// Marks the entry at `position` removed and no longer approved. The entry keeps its place.
pub fn mark_removed(view: &mut AccountView, position: usize) -> Result<()> {
    let mut entry = entry_mut(view, position)?;
    entry.removed = PodBool::from(true);
    entry.approved = PodBool::from(false);

    Ok(())
}

/// A removed version cannot be approved, because it has no document.
pub fn set_version_approved(view: &mut AccountView, version: &SemverV1, approved: bool) -> Result<()> {
    let position = {
        let data = load(view)?;
        let index = Index::parse(&data)?;
        index.live_entry(version)?;

        index.find(version).map_err(|_| RegistryError::VersionNotPublished)?
    };

    entry_mut(view, position)?.approved = PodBool::from(approved);

    Ok(())
}

/// Clears the approved bit of every version. `approve` calls it when it lists the implementation, so
/// the listing revives no earlier approval.
pub fn clear_approvals(view: &mut AccountView) -> Result<()> {
    let count = Index::parse(&load(view)?)?.versions.len();

    (0..count).try_for_each(|position| {
        entry_mut(view, position)?.approved = PodBool::from(false);

        Ok(())
    })
}

/// A pin stays with the version across unapproval.
pub fn set_builder_pin(view: &mut AccountView, payer: &AccountView, record: BuilderPinV1) -> Result<()> {
    let start = {
        let data = load(view)?;
        let index = Index::parse(&data)?;
        require!(!index.pins.iter().any(|pin| pin.version() == record.version()), RegistryError::BuilderPinExists);

        data.len()
    };

    let bytes = bytes_of(&record);
    let end = start.checked_add(bytes.len()).ok_or(ProgramError::ArithmeticOverflow)?;
    anchor_lang::realloc_account(view, end, payer, true)?;
    let mut data = view.try_borrow_mut()?;
    data.get_mut(start..end).ok_or(RegistryError::WrongAccount)?.copy_from_slice(bytes);

    Ok(())
}

fn entry_mut(view: &mut AccountView, position: usize) -> Result<RefMut<'_, VersionEntryV1>> {
    let start = entry_offset(position)?;
    let end = start.checked_add(ENTRY_LEN).ok_or(ProgramError::ArithmeticOverflow)?;

    RefMut::try_map(view.try_borrow_mut()?, |data| {
        data.get_mut(start..end).and_then(|bytes| bytemuck::try_from_bytes_mut(bytes).ok()).ok_or(())
    })
    .map_err(|_| RegistryError::WrongAccount.into())
}

/// Appends an implementation index to an interface's approved list. `payer` funds 32 bytes.
pub fn push_approved(view: &mut AccountView, payer: &AccountView, implementation_index: &Address) -> Result<()> {
    let len = {
        let data = load(view)?;
        let index = Index::parse(&data)?;

        require!(!index.approves(implementation_index), RegistryError::AlreadyApproved);

        data.len()
    };

    let grown = len.checked_add(APPROVED_LEN).ok_or(ProgramError::ArithmeticOverflow)?;
    anchor_lang::realloc_account(view, grown, payer, true)?;

    let mut data = view.try_borrow_mut()?;
    data.get_mut(len..grown).ok_or(RegistryError::WrongAccount)?.copy_from_slice(implementation_index.as_ref());
    drop(data);

    let mut header = header_during_change(view)?;
    header.approved_count = add(header.approved_count, 1)?;

    Ok(())
}

/// Moves the last approved address into the gap of `implementation_index`, then shrinks. The rent
/// of the 32 bytes goes to `recipient`.
pub fn remove_approved(view: &mut AccountView, recipient: &AccountView, implementation_index: &Address) -> Result<()> {
    let gap = {
        let data = load(view)?;
        let index = Index::parse(&data)?;
        let position = index.approved.iter().position(|approved| approved == implementation_index);
        let position = position.ok_or(RegistryError::NotApproved)?;

        Gap { offset: approved_offset(index.header.version_count.get(), u32_from(position)?)?, len: data.len() }
    };

    let last_start = gap.len.checked_sub(APPROVED_LEN).ok_or(ProgramError::ArithmeticOverflow)?;
    let mut data = view.try_borrow_mut()?;
    let last: [u8; APPROVED_LEN] =
        data.get(last_start..gap.len).and_then(|last| last.try_into().ok()).ok_or(RegistryError::WrongAccount)?;
    data.get_mut(gap.offset..)
        .and_then(|rest| rest.get_mut(..APPROVED_LEN))
        .ok_or(RegistryError::WrongAccount)?
        .copy_from_slice(&last);

    drop(data);

    let mut header = header_during_change(view)?;
    header.approved_count = sub(header.approved_count, 1)?;
    drop(header);

    anchor_lang::realloc_account(view, last_start, recipient, false)
}

/// Where a new entry goes, and the account length before the change.
struct Placement {
    position: usize,
    len: usize,
}

/// The byte offset of the address that `remove_approved` takes out, and the account length.
struct Gap {
    offset: usize,
    len: usize,
}

fn header_during_change(view: &mut AccountView) -> Result<RefMut<'_, VersionIndexV1>> {
    owned_fixed_mut(view, VersionIndexV1::DISCRIMINATOR)
}

fn entry_offset(position: usize) -> Result<usize> {
    position
        .checked_mul(ENTRY_LEN)
        .and_then(|offset| offset.checked_add(FIXED_LEN))
        .ok_or(ProgramError::ArithmeticOverflow)
}

fn approved_offset(version_count: u32, approved_position: u32) -> Result<usize> {
    let versions = usize::try_from(version_count).map_err(|_| ProgramError::ArithmeticOverflow)?;
    let approved = usize::try_from(approved_position).map_err(|_| ProgramError::ArithmeticOverflow)?;

    approved
        .checked_mul(APPROVED_LEN)
        .and_then(|offset| offset.checked_add(entry_offset(versions).ok()?))
        .ok_or(ProgramError::ArithmeticOverflow)
}

fn u32_from(value: usize) -> Result<u32> {
    u32::try_from(value).map_err(|_| ProgramError::ArithmeticOverflow)
}

fn add(count: PodU32, value: u32) -> Result<PodU32> {
    count.get().checked_add(value).map(PodU32::from).ok_or(ProgramError::ArithmeticOverflow)
}

fn sub(count: PodU32, value: u32) -> Result<PodU32> {
    count.get().checked_sub(value).map(PodU32::from).ok_or(ProgramError::ArithmeticOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::spec_address;

    #[test]
    fn layouts_are_pinned() {
        assert_eq!(core::mem::size_of::<VersionIndexV1>(), 219);
        assert_eq!(ENTRY_LEN, 17);
        assert_eq!(FIXED_LEN, 227);
    }

    fn entry(minor: u16, approved: bool) -> VersionEntryV1 {
        VersionEntryV1 {
            version: crate::state::semver(1, minor, 0),
            publish_slot: PodU64::from(9),
            approved: PodBool::from(approved),
            removed: PodBool::from(false),
            tier: 1,
        }
    }

    fn index_bytes(versions: &[VersionEntryV1], approved: &[Address]) -> Vec<u8> {
        let count = |len: usize| PodU32::from(u32::try_from(len).unwrap_or(u32::MAX));
        let header = VersionIndexV1 {
            version_count: count(versions.len()),
            approved_count: count(approved.len()),
            ..VersionIndexV1::zeroed()
        };

        [&[0u8; 8][..], bytes_of(&header), bytemuck::cast_slice(versions), bytemuck::cast_slice(approved)].concat()
    }

    #[test]
    fn reads_both_lists_in_place() {
        let approved = [Address::new_from_array([4; 32])];
        let bytes = index_bytes(&[entry(0, true), entry(2, false)], &approved);
        let index = Index::parse(&bytes).unwrap();

        assert_eq!(index.versions.len(), 2);
        assert_eq!(index.find(&crate::state::semver(1, 2, 0)), Ok(1));
        assert_eq!(index.find(&crate::state::semver(1, 1, 0)), Err(1));
        assert!(index.entry(&crate::state::semver(1, 0, 0)).unwrap().approved.get());
        assert!(index.approves(&approved[0]));
    }

    fn interface_bytes(policy: bool, approved: &[Address]) -> Vec<u8> {
        let mut bytes = index_bytes(&[], approved);
        let header: &mut VersionIndexV1 = bytemuck::from_bytes_mut(&mut bytes[8..FIXED_LEN]);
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
            (true, &[listed][..], &approved_at_1, Some(1), true),
            (true, &[listed], &approved_at_1, Some(0), true),
            (false, &[listed], &approved_at_1, Some(1), false),
            (true, &[], &approved_at_1, Some(1), false),
            (true, &[listed], &approved_at_1, Some(2), false),
            (true, &[listed], &approved_at_1, None, false),
            (true, &[listed], &unapproved, Some(1), false),
            (true, &[listed], &removed_at_2, Some(2), false),
        ];

        for (policy, list, implementation, tier, expected) in cases {
            let interface = interface_bytes(policy, list);
            let interface = Index::parse(&interface).unwrap();
            let implementation = Index::parse(implementation).unwrap();

            assert_eq!(interface.policy_approves(&listed, &implementation, tier), expected, "{policy} {tier:?}");
        }
    }

    #[test]
    fn a_pinned_version_requires_explicit_approval_of_its_successor() {
        let listed = Address::new_from_array([4; 32]);
        let unpinned = tiered(0, true, false, 1);
        let version = tiered(1, false, false, 1);
        let pin = BuilderPin { program: spec_address(&listed), deployment_slot: 17 };
        let mut bytes = index_bytes(&[unpinned, version], &[]);
        let header: &mut VersionIndexV1 = bytemuck::from_bytes_mut(&mut bytes[8..FIXED_LEN]);
        header.kind = DocumentKind::Implementation.into();
        let record = BuilderPinV1::new(bytemuck::cast(version.version), pin);
        bytes.extend_from_slice(bytes_of(&record));

        let implementation = Index::parse(&bytes).unwrap();
        let interface = interface_bytes(true, &[listed]);
        let interface = Index::parse(&interface).unwrap();
        assert_eq!(implementation.builder_pin(&version.version), Some(pin));
        assert!(!interface.policy_approves(&listed, &implementation, Some(1)));
    }

    #[test]
    fn refuses_lists_that_the_counts_do_not_give() {
        let mut bytes = index_bytes(&[entry(0, true)], &[]);
        bytes.push(0);

        assert!(Index::parse(&bytes).is_err());
        assert!(Index::parse(&bytes[..FIXED_LEN]).is_err());
    }
}
