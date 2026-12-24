use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use crate::wire::code::wire_code;
use crate::wire::pod::{PodU16, PodU32};
use crate::wire::region::Region;
use crate::wire::{Checked, Reserved};
use crate::{Address, SpecError, ValueType};

pub const SCOPE_SEED: &[u8] = b"scope";
/// The seed of the registry account that holds a scope's pending loosening, after the scope address.
pub const SCOPE_CHANGE_SEED: &[u8] = b"scope_change";

/// The seeds of a wallet's own scope, before the bump. The indexed scope has three seeds, so the two forms never
/// share an address.
pub fn own_scope_seeds(owner: &Address) -> [&[u8]; 2] {
    [SCOPE_SEED, &owner.0]
}
pub const SCOPE_DEFAULTS_SEED: &[u8] = b"scope defaults";
pub const SCOPE_DEFAULTS_DISCRIMINATOR: [u8; 8] = [188, 13, 147, 34, 65, 207, 102, 206];
pub const SCOPE_DEFAULTS_VERSION: u8 = 1;
/// Where the entries start, after the discriminator, the header and the `u32` entry count.
pub const SCOPE_DEFAULTS_HEADER_LEN: usize = 20;
pub const SCOPE_DISCRIMINATOR: [u8; 8] = [212, 27, 141, 63, 221, 164, 102, 214];
pub const SCOPE_VERSION: u8 = 2;
pub const MAX_LIMITS: usize = 4;
pub const RULE_LEN: usize = 94;
pub const GUARD_CONFIG_SEED: &[u8] = b"guard";
pub const GUARD_COUNTER_SEED: &[u8] = b"breaker";

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum ScopeLock {
        Editable = 0,
        NarrowOnly = 1,
        Frozen = 2,
    }
}

wire_code! {
    /// Whether `execute` enforces the scope. Anyone can create a principal's own scope, so the scope
    /// binds only after its authority signs a change.
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum Enforcement {
        Unenforced = 0,
        Enforced = 1,
    }
}

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum ScopeOp {
        Equal = 0,
        Less = 1,
        AtMost = 2,
        Greater = 3,
        AtLeast = 4,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod, Zeroable)]
pub struct GuardTarget {
    pub program: Address,
    pub config: Address,
}

pub const SCOPE_GUARDS_VERSION: u8 = 2;
pub const MAX_GUARDS: usize = 4;
const GUARD_SLOT_EMPTY: GuardTarget = GuardTarget { program: Address([0; 32]), config: Address([0; 32]) };

/// The guards of a scope. The registry calls each before hook in list order before the first step,
/// and each after hook in the same order after the last step.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod, Zeroable)]
pub struct ScopeGuardsV2 {
    pub version: u8,
    pub count: u8,
    pub reserved: Reserved<6>,
    pub guards: [GuardTarget; MAX_GUARDS],
}

const _: () = {
    assert!(core::mem::size_of::<GuardTarget>() == 64);
    assert!(core::mem::align_of::<GuardTarget>() == 1);
    assert!(core::mem::offset_of!(GuardTarget, config) == 32);
    assert!(core::mem::size_of::<ScopeGuardsV2>() == 264);
    assert!(core::mem::align_of::<ScopeGuardsV2>() == 1);
    assert!(core::mem::offset_of!(ScopeGuardsV2, count) == 1);
    assert!(core::mem::offset_of!(ScopeGuardsV2, reserved) == 2);
    assert!(core::mem::offset_of!(ScopeGuardsV2, guards) == 8);
};

impl ScopeGuardsV2 {
    /// A list with no guard.
    pub const NONE: Self = Self {
        version: SCOPE_GUARDS_VERSION,
        count: 0,
        reserved: Reserved::ZERO,
        guards: [GUARD_SLOT_EMPTY; MAX_GUARDS],
    };

    /// Each listed guard names a program and a config, and each slot after the list is zero.
    pub fn parse(bytes: &[u8]) -> Result<&Self, SpecError> {
        let guards: &Self = bytemuck::try_from_bytes(bytes).map_err(|_| SpecError::LengthMismatch)?;
        if guards.version != SCOPE_GUARDS_VERSION {
            return Err(SpecError::UnsupportedVersion);
        }

        let (listed, vacant) = guards.guards.split_at_checked(usize::from(guards.count)).ok_or(SpecError::BadIndex)?;
        let empty = Address::default();
        let named = listed.iter().all(|guard| guard.program != empty && guard.config != empty);
        if !guards.reserved.is_zero() || !named || vacant.iter().any(|guard| *guard != GuardTarget::zeroed()) {
            return Err(SpecError::NotCanonical);
        }

        Ok(guards)
    }

    pub fn guards(&self) -> Result<&[GuardTarget], SpecError> {
        self.guards.get(..usize::from(self.count)).ok_or(SpecError::BadIndex)
    }

    /// The list with `guard` at its end. A listed program or a fifth guard fails.
    pub fn with_added(&self, guard: GuardTarget) -> Result<Self, SpecError> {
        if self.guards()?.iter().any(|listed| listed.program == guard.program) {
            return Err(SpecError::NotCanonical);
        }

        let mut added = *self;
        *added.guards.get_mut(usize::from(self.count)).ok_or(SpecError::BadIndex)? = guard;
        added.count = self.count.checked_add(1).ok_or(SpecError::BadIndex)?;

        Self::parse(bytemuck::bytes_of(&added)).copied()
    }

    /// The list without the guard of `program`, with the later guards in their order. A program that
    /// is not listed fails.
    pub fn without(&self, program: &Address) -> Result<Self, SpecError> {
        let listed = self.guards()?;
        let at = listed.iter().position(|guard| guard.program == *program).ok_or(SpecError::BadIndex)?;
        let mut kept = listed.iter().enumerate().filter(|(index, _)| *index != at).map(|(_, guard)| *guard);

        kept.try_fold(Self::NONE, |list, guard| list.with_added(guard))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod, Zeroable)]
pub struct ScopeHeader {
    pub version: u8,
    pub lock: Checked<ScopeLock, 1>,
    /// The hours that a loosening of an editable scope waits before it applies. Zero applies it at once.
    pub loosen_delay_hours: PodU16,
    pub creator: Address,
    pub index: PodU16,
    pub authority: Address,
    pub maximum_age: PodU32,
    pub enforcement: Checked<Enforcement, 1>,
    pub reserved: Reserved<1>,
    /// A nonzero address makes the registry enforce that scope instead of this one.
    pub follows: Address,
    pub guards: ScopeGuardsV2,
}

impl ScopeHeader {
    pub fn check(&self) -> Result<(), SpecError> {
        if self.version != SCOPE_VERSION {
            return Err(SpecError::UnsupportedVersion);
        }

        self.lock()?;
        self.enforcement()?;
        if !self.reserved.is_zero() {
            return Err(SpecError::NotCanonical);
        }

        ScopeGuardsV2::parse(bytemuck::bytes_of(&self.guards)).map(drop)
    }

    pub fn lock(&self) -> Result<ScopeLock, SpecError> {
        self.lock.get()
    }

    pub fn enforcement(&self) -> Result<Enforcement, SpecError> {
        self.enforcement.get()
    }

    pub fn guards(&self) -> Result<&[GuardTarget], SpecError> {
        self.guards.guards()
    }

    /// The scope that this one follows, or `None` for a zero address.
    pub fn follows(&self) -> Option<Address> {
        (self.follows != Address::default()).then_some(self.follows)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Pod, Zeroable)]
pub struct ScopeLimit {
    pub input: [u8; 32],
    pub value: [u8; 32],
    pub op: Checked<ScopeOp, 1>,
    pub value_type: u8,
    pub reserved: Reserved<2>,
}

impl ScopeLimit {
    pub fn op(&self) -> Result<ScopeOp, SpecError> {
        self.op.get()
    }

    pub fn value_type(&self) -> Result<ValueType, SpecError> {
        ValueType::try_from(self.value_type)
    }

    fn check(&self) -> Result<(), SpecError> {
        self.op()?;
        self.value_type()?;

        match self.reserved.is_zero() {
            true => Ok(()),
            false => Err(SpecError::NotCanonical),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod, Zeroable)]
pub struct ScopeEntry {
    pub key: [u8; 32],
    pub rule: [u8; RULE_LEN],
    pub rule_len: u8,
    pub limit_count: u8,
    pub limits: [ScopeLimit; MAX_LIMITS],
}

impl ScopeEntry {
    pub fn rule(&self) -> Result<&str, SpecError> {
        let (rule, rest) = self.rule.split_at_checked(usize::from(self.rule_len)).ok_or(SpecError::BadCode)?;
        if rule.is_empty() || rest.iter().any(|byte| *byte != 0) {
            return Err(SpecError::BadCode);
        }

        core::str::from_utf8(rule).map_err(|_| SpecError::BadCode)
    }

    pub fn limits(&self) -> Result<&[ScopeLimit], SpecError> {
        self.limits.get(..usize::from(self.limit_count)).ok_or(SpecError::BadCode)
    }

    /// The entry is in its one encoding: a rule with a zero tail, limits with known codes, and zero in
    /// each limit slot after the last limit.
    pub fn check(&self) -> Result<(), SpecError> {
        self.rule()?;
        let (used, unused) = self.limits.split_at_checked(usize::from(self.limit_count)).ok_or(SpecError::BadCode)?;
        used.iter().try_for_each(ScopeLimit::check)?;

        match unused.iter().all(|limit| *limit == ScopeLimit::zeroed()) {
            true => Ok(()),
            false => Err(SpecError::NotCanonical),
        }
    }

    pub fn compare(&self, other: &Self) -> core::cmp::Ordering {
        self.key
            .cmp(&other.key)
            .then_with(|| self.limits.cmp(&other.limits))
            .then(self.limit_count.cmp(&other.limit_count))
    }
}

/// Where the entries start, after the discriminator, the header and the `u32` entry count.
pub const SCOPE_HEADER_LEN: usize = 384;
pub const SCOPE_ENTRY_LEN: usize = 400;

const _: () = {
    assert!(core::mem::size_of::<ScopeHeader>() == SCOPE_HEADER_LEN - 12);
    assert!(core::mem::align_of::<ScopeHeader>() == 1);
    assert!(core::mem::offset_of!(ScopeHeader, version) == 0);
    assert!(core::mem::offset_of!(ScopeHeader, lock) == 1);
    assert!(core::mem::offset_of!(ScopeHeader, loosen_delay_hours) == 2);
    assert!(core::mem::offset_of!(ScopeHeader, creator) == 4);
    assert!(core::mem::offset_of!(ScopeHeader, index) == 36);
    assert!(core::mem::offset_of!(ScopeHeader, authority) == 38);
    assert!(core::mem::offset_of!(ScopeHeader, maximum_age) == 70);
    assert!(core::mem::offset_of!(ScopeHeader, enforcement) == 74);
    assert!(core::mem::offset_of!(ScopeHeader, reserved) == 75);
    assert!(core::mem::offset_of!(ScopeHeader, follows) == 76);
    assert!(core::mem::offset_of!(ScopeHeader, guards) == 108);
    assert!(core::mem::size_of::<ScopeEntry>() == SCOPE_ENTRY_LEN);
    assert!(core::mem::align_of::<ScopeEntry>() == 1);
    assert!(core::mem::offset_of!(ScopeEntry, key) == 0);
    assert!(core::mem::offset_of!(ScopeEntry, rule) == 32);
    assert!(core::mem::offset_of!(ScopeEntry, rule_len) == 126);
    assert!(core::mem::offset_of!(ScopeEntry, limit_count) == 127);
    assert!(core::mem::offset_of!(ScopeEntry, limits) == 128);
    assert!(core::mem::size_of::<ScopeLimit>() == 68);
    assert!(core::mem::align_of::<ScopeLimit>() == 1);
    assert!(core::mem::offset_of!(ScopeLimit, input) == 0);
    assert!(core::mem::offset_of!(ScopeLimit, value) == 32);
    assert!(core::mem::offset_of!(ScopeLimit, op) == 64);
    assert!(core::mem::offset_of!(ScopeLimit, value_type) == 65);
    assert!(core::mem::offset_of!(ScopeLimit, reserved) == 66);
};

/// The start of every wallet's own scope: its maximum message age and its entries.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod, Zeroable)]
pub struct ScopeDefaultsHeader {
    pub version: u8,
    pub reserved: Reserved<3>,
    pub maximum_age: PodU32,
}

const _: () = {
    assert!(core::mem::size_of::<ScopeDefaultsHeader>() == SCOPE_DEFAULTS_HEADER_LEN - 12);
    assert!(core::mem::align_of::<ScopeDefaultsHeader>() == 1);
    assert!(core::mem::offset_of!(ScopeDefaultsHeader, version) == 0);
    assert!(core::mem::offset_of!(ScopeDefaultsHeader, reserved) == 1);
    assert!(core::mem::offset_of!(ScopeDefaultsHeader, maximum_age) == 4);
};

pub struct ScopeDefaults<'a> {
    pub header: &'a ScopeDefaultsHeader,
    pub entries: &'a [ScopeEntry],
}

impl<'a> ScopeDefaults<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let region = Region::new(bytes);
        if region.slice(0, 8)? != SCOPE_DEFAULTS_DISCRIMINATOR {
            return Err(SpecError::WrongKind);
        }

        let header: &ScopeDefaultsHeader = region.fixed(8)?;
        if header.version != SCOPE_DEFAULTS_VERSION || !header.reserved.is_zero() {
            return Err(SpecError::UnsupportedVersion);
        }

        let entries: &[ScopeEntry] = region.counted_tail(SCOPE_DEFAULTS_HEADER_LEN)?;
        entries.iter().try_for_each(ScopeEntry::check)?;

        Ok(Self { header, entries })
    }
}

pub struct Scope<'a> {
    pub header: &'a ScopeHeader,
    pub entries: &'a [ScopeEntry],
}

impl<'a> Scope<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let region = Region::new(bytes);
        if region.slice(0, 8)? != SCOPE_DISCRIMINATOR {
            return Err(SpecError::WrongKind);
        }

        let header: &ScopeHeader = region.fixed(8)?;
        header.check()?;
        let entries: &[ScopeEntry] = region.counted_tail(SCOPE_HEADER_LEN)?;
        entries.iter().try_for_each(ScopeEntry::check)?;

        Ok(Self { header, entries })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use bytemuck::bytes_of;
    use proptest::prelude::*;
    use sha2::{Digest, Sha256};
    use std::vec::Vec;

    use super::*;

    #[test]
    fn discriminators_match_their_names() {
        for (name, discriminator) in
            [("account:ScopeV1", SCOPE_DISCRIMINATOR), ("account:ScopeDefaultsV1", SCOPE_DEFAULTS_DISCRIMINATOR)]
        {
            assert_eq!(Sha256::digest(name).get(..8), Some(discriminator.as_slice()));
        }
    }

    #[test]
    fn the_own_scope_seeds_differ_in_length_from_the_indexed_seeds() {
        let owner = Address([5; 32]);
        let own = own_scope_seeds(&owner);
        let indexed: [&[u8]; 3] = [SCOPE_SEED, &owner.0, &[0, 0]];
        assert_eq!(own.len(), 2);
        assert_eq!(indexed.len(), 3);
        assert_eq!(own, [SCOPE_SEED, &owner.0[..]]);
    }

    #[test]
    fn the_own_scope_address_is_not_an_indexed_scope_address() {
        let registry = solana_address::Address::from_str_const("RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky");
        let owner = Address([5; 32]);
        let own = solana_address::Address::find_program_address(&own_scope_seeds(&owner), &registry).0;
        let indexed = solana_address::Address::find_program_address(&[SCOPE_SEED, &owner.0, &[0, 0]], &registry).0;
        assert_ne!(own, indexed);
    }

    #[test]
    fn scope_guards_bytes_are_pinned_and_a_gap_or_a_fifth_guard_is_refused() {
        let target = GuardTarget { program: Address([1; 32]), config: Address([2; 32]) };
        let mut guards = ScopeGuardsV2 { version: SCOPE_GUARDS_VERSION, count: 1, ..ScopeGuardsV2::zeroed() };
        guards.guards[0] = target;
        let bytes = bytes_of(&guards).to_vec();
        assert_eq!(bytes.get(..9), Some(&[2, 1, 0, 0, 0, 0, 0, 0, 1][..]));
        assert_eq!(bytes.get(40..41), Some(&[2][..]));
        assert!(ScopeGuardsV2::parse(&bytes).is_ok());

        let gap = ScopeGuardsV2 { count: 0, ..guards };
        assert_eq!(ScopeGuardsV2::parse(bytes_of(&gap)).err(), Some(SpecError::NotCanonical));
        let fifth = ScopeGuardsV2 { count: 5, ..guards };
        assert_eq!(ScopeGuardsV2::parse(bytes_of(&fifth)).err(), Some(SpecError::BadIndex));
        let mut reserved = bytes.clone();
        reserved[2] = 1;
        assert_eq!(ScopeGuardsV2::parse(&reserved).err(), Some(SpecError::NotCanonical));

        let four = (1..=4).try_fold(ScopeGuardsV2::NONE, |list, program| {
            list.with_added(GuardTarget { program: Address([program; 32]), config: Address([9; 32]) })
        });
        assert_eq!(four.map(|list| list.count), Ok(4));
        let fifth = four.and_then(|list| list.with_added(GuardTarget { program: Address([5; 32]), ..target }));
        assert_eq!(fifth.err(), Some(SpecError::BadIndex));
    }

    proptest! {
        #[test]
        fn scope_parsing_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
            let _ = Scope::parse(&bytes);
        }

        #[test]
        fn scope_defaults_parsing_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
            let _ = ScopeDefaults::parse(&bytes);
        }

        #[test]
        fn scope_defaults_round_trip(age in 120u32..=2_592_000) {
            let header = ScopeDefaultsHeader {
                version: SCOPE_DEFAULTS_VERSION,
                maximum_age: PodU32::new(age),
                ..ScopeDefaultsHeader::zeroed()
            };
            let bytes = [SCOPE_DEFAULTS_DISCRIMINATOR.as_slice(), bytes_of(&header), &[0; 4]].concat();
            let defaults = ScopeDefaults::parse(&bytes).unwrap();
            prop_assert_eq!(defaults.header, &header);
            prop_assert!(defaults.entries.is_empty());
        }

        #[test]
        fn adding_then_removing_a_guard_keeps_the_others_in_order(programs in proptest::collection::btree_set(1u8.., 1..=MAX_GUARDS), at in any::<prop::sample::Index>()) {
            let targets: Vec<GuardTarget> =
                programs.iter().map(|program| GuardTarget { program: Address([*program; 32]), config: Address([1; 32]) }).collect();
            let list = targets.iter().try_fold(ScopeGuardsV2::NONE, |list, guard| list.with_added(*guard)).unwrap();
            let removed = at.get(&targets).program;
            let expected: Vec<GuardTarget> = targets.iter().filter(|guard| guard.program != removed).copied().collect();

            prop_assert_eq!(list.guards().unwrap(), targets.as_slice());
            let without = list.without(&removed).unwrap();
            prop_assert_eq!(without.guards().unwrap(), expected.as_slice());
            prop_assert_eq!(list.with_added(targets[0]).err(), Some(SpecError::NotCanonical));
            prop_assert_eq!(list.without(&Address([0; 32])).err(), Some(SpecError::BadIndex));
        }

        #[test]
        fn scope_guards_parsing_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
            let _ = ScopeGuardsV2::parse(&bytes);
        }

        #[test]
        fn scope_guards_round_trip(targets in proptest::collection::vec((1u8.., 1u8..), 0..=MAX_GUARDS)) {
            let mut guards = ScopeGuardsV2 {
                version: SCOPE_GUARDS_VERSION,
                count: u8::try_from(targets.len()).unwrap(),
                ..ScopeGuardsV2::zeroed()
            };
            for (slot, (program, config)) in guards.guards.iter_mut().zip(&targets) {
                *slot = GuardTarget { program: Address([*program; 32]), config: Address([*config; 32]) };
            }

            let parsed = ScopeGuardsV2::parse(bytes_of(&guards)).unwrap();
            prop_assert_eq!(parsed, &guards);
            prop_assert_eq!(parsed.guards().map(<[GuardTarget]>::len), Ok(targets.len()));
        }

        #[test]
        fn a_scope_round_trips(
            index in any::<u16>(),
            authority in any::<[u8; 32]>(),
            age in 120u32..=2_592_000,
            delay in any::<u16>(),
            enforced in any::<bool>(),
        ) {
            let enforcement = if enforced { Enforcement::Enforced } else { Enforcement::Unenforced };
            let header = ScopeHeader {
                version: SCOPE_VERSION,
                loosen_delay_hours: PodU16::new(delay),
                index: PodU16::new(index),
                authority: Address(authority),
                maximum_age: PodU32::new(age),
                enforcement: Checked::new(enforcement),
                follows: Address(authority),
                guards: ScopeGuardsV2::NONE,
                ..ScopeHeader::zeroed()
            };
            let bytes = [SCOPE_DISCRIMINATOR.as_slice(), bytes_of(&header), &[0; 4]].concat();
            let scope = Scope::parse(&bytes).unwrap();
            prop_assert_eq!(scope.header, &header);
            prop_assert_eq!(scope.header.enforcement(), Ok(enforcement));
            prop_assert!(scope.entries.is_empty());
        }
    }

    #[test]
    fn refuses_an_enforcement_that_names_no_state() {
        let header = ScopeHeader { version: SCOPE_VERSION, guards: ScopeGuardsV2::NONE, ..ScopeHeader::zeroed() };
        let mut bytes = [SCOPE_DISCRIMINATOR.as_slice(), bytes_of(&header), &[0; 4]].concat();
        assert!(Scope::parse(&bytes).is_ok());
        bytes[8 + 74] = 2;

        assert!(Scope::parse(&bytes).is_err());
    }

    #[test]
    fn a_scope_header_refuses_a_reserved_byte_and_a_bad_guard_list() {
        let header = ScopeHeader { version: SCOPE_VERSION, guards: ScopeGuardsV2::NONE, ..ScopeHeader::zeroed() };
        let bytes = [SCOPE_DISCRIMINATOR.as_slice(), bytes_of(&header), &[0; 4]].concat();
        let mut reserved = bytes.clone();
        reserved[8 + 75] = 1;
        let mut guards = bytes.clone();
        guards[8 + 108] = 1;

        assert_eq!(Scope::parse(&reserved).err(), Some(SpecError::NotCanonical));
        assert_eq!(Scope::parse(&guards).err(), Some(SpecError::UnsupportedVersion));
        assert_eq!(header.follows(), None);
    }

    /// An entry with the rule `org:ore.com` and no limit.
    fn organization_entry() -> ScopeEntry {
        let mut entry = ScopeEntry::zeroed();
        entry.rule[..11].copy_from_slice(b"org:ore.com");
        entry.rule_len = 11;

        entry
    }

    fn scope_of(entry: &ScopeEntry) -> Vec<u8> {
        let header = ScopeHeader { version: SCOPE_VERSION, guards: ScopeGuardsV2::NONE, ..ScopeHeader::zeroed() };

        [SCOPE_DISCRIMINATOR.as_slice(), bytes_of(&header), &1u32.to_le_bytes(), bytes_of(entry)].concat()
    }

    #[test]
    fn a_scope_refuses_an_entry_in_another_encoding() {
        let limit = ScopeLimit { value_type: 4, ..ScopeLimit::zeroed() };
        let mut limited = ScopeEntry { limit_count: 1, ..organization_entry() };
        limited.limits[0] = limit;
        let bytes = scope_of(&limited);
        let limits = SCOPE_HEADER_LEN + core::mem::offset_of!(ScopeEntry, limits);
        let edit = |offset: usize, byte: u8| {
            let mut edited = bytes.clone();
            edited[limits..][offset] = byte;

            Scope::parse(&edited).err()
        };

        assert!(Scope::parse(&bytes).is_ok());
        assert_eq!(edit(66, 1), Some(SpecError::NotCanonical));
        assert_eq!(edit(65, 0x7f), Some(SpecError::BadCode));
        assert_eq!(edit(68 + 65, 4), Some(SpecError::NotCanonical));
        assert_eq!(
            Scope::parse(&scope_of(&ScopeEntry { rule_len: 0, ..organization_entry() })).err(),
            Some(SpecError::BadCode)
        );
    }

    #[test]
    fn a_scope_refuses_a_count_that_differs_from_its_entries() {
        let header = ScopeHeader { version: SCOPE_VERSION, guards: ScopeGuardsV2::NONE, ..ScopeHeader::zeroed() };
        let start = [SCOPE_DISCRIMINATOR.as_slice(), bytes_of(&header)].concat();
        let entry = bytes_of(&organization_entry()).to_vec();
        let one = [&start[..], &1u32.to_le_bytes(), &entry].concat();

        assert_eq!(Scope::parse(&one).map(|scope| scope.entries.len()), Ok(1));
        for (count, tail) in [(0u32, &entry[..]), (2, &entry[..]), (1, &entry[1..]), (u32::MAX, &[][..])] {
            let bytes = [&start[..], &count.to_le_bytes(), tail].concat();
            assert_eq!(Scope::parse(&bytes).err(), Some(SpecError::LengthMismatch));
        }
    }
}
