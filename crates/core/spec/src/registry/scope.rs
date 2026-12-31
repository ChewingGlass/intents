use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use crate::chain::cluster::Cluster;
use crate::limits::{ACCOUNT_GROWTH_PER_INSTRUCTION, MAX_DOCUMENT_NAME, MAX_ORGANIZATION_NAME};
use crate::wire::code::wire_code;
use crate::wire::pod::{PodU16, PodU32, PodU64};
use crate::wire::region::{length_prefixed, Region};
use crate::wire::{text_offset, Checked, Reserved};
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
pub const SCOPE_DEFAULTS_VERSION: u8 = 3;
/// Where the entries start, after the discriminator, the header and the `u32` entry count.
pub const SCOPE_DEFAULTS_HEADER_LEN: usize = text_offset(8 + core::mem::size_of::<ScopeDefaultsHeader>() + 4);
pub const SCOPE_DISCRIMINATOR: [u8; 8] = [212, 27, 141, 63, 221, 164, 102, 214];
pub const SCOPE_VERSION: u8 = 7;
pub const MAX_LIMITS: usize = 4;
/// The longest rule, `impl:<organization>/<name>@65535.65535.65535`.
pub const RULE_LEN: usize = "impl:/@65535.65535.65535".len() + MAX_ORGANIZATION_NAME + MAX_DOCUMENT_NAME;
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
    /// Whose scope an account is. Only `create_own_scope` writes `Own`, and only in the account at the
    /// own scope PDA of `creator`.
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum ScopeKind {
        /// A scope at the PDA of its creator and its index.
        Indexed = 0,
        Own = 1,
    }
}

wire_code! {
    /// What an entry does to a step that its rule names. An allow entry permits the step when its
    /// limits hold. A restriction permits nothing, and every step that its rule names must hold its
    /// limits. A restriction without limits refuses every such step.
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum EntryEffect {
        Allow = 0,
        Restrict = 1,
    }
}

/// An entry as the scope check reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryForm<'a> {
    /// Permits a step when these limits hold. An empty list permits every step of the rule.
    Allow(&'a [ScopeLimit]),
    /// Every step of the rule must hold these limits. The list is not empty.
    Limit(&'a [ScopeLimit]),
    Deny,
}

wire_code! {
    #[derive(CheckedBitPattern, NoUninit)]
    pub enum ScopeOp {
        Equal = 0,
        Less = 1,
        AtMost = 2,
        Greater = 3,
        AtLeast = 4,
        /// The input is an address in the principal's own label book. The value names the kind of
        /// its entry, or is zero for any kind (`labels::BookLimit`).
        InLabelBook = 5,
    }
}

/// A guard of a scope. `executor` is the registry's PDA `[EXECUTOR_SEED, program]` with its bump,
/// which signs both hooks. The registry derives it when it writes the guard, so `execute` reads it
/// and searches no bump.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod, Zeroable, Entry)]
pub struct GuardTarget {
    pub program: Address,
    pub config: Address,
    pub executor: Address,
    pub executor_bump: u8,
    pub reserved: Reserved<1>,
}

pub const SCOPE_GUARDS_VERSION: u8 = 3;
pub const MAX_GUARDS: usize = 4;
const GUARD_SLOT_EMPTY: GuardTarget = GuardTarget {
    program: Address([0; 32]),
    config: Address([0; 32]),
    executor: Address([0; 32]),
    executor_bump: 0,
    reserved: Reserved::ZERO,
};
const EMPTY_SLOTS: [GuardTarget; MAX_GUARDS] = [GUARD_SLOT_EMPTY; MAX_GUARDS];

/// One compare of the bytes of `slots`, which costs less than a compare of each field.
fn bytes_of_slots(slots: &[GuardTarget]) -> &[u8] {
    bytemuck::cast_slice(slots)
}

/// The guards of a scope. The registry calls each before hook in list order before the first step,
/// and each after hook in the same order after the last step.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod, Zeroable, Entry)]
pub struct ScopeGuardsV3 {
    pub version: u8,
    pub count: u8,
    pub reserved: Reserved<6>,
    pub guards: [GuardTarget; MAX_GUARDS],
}

const _: () = {
    assert!(core::mem::size_of::<GuardTarget>() == 98);
    assert!(core::mem::offset_of!(GuardTarget, executor) == 64);
    assert!(core::mem::offset_of!(GuardTarget, executor_bump) == 96);
    assert!(core::mem::size_of::<ScopeGuardsV3>() == 400);
};

impl ScopeGuardsV3 {
    /// A list with no guard.
    pub const NONE: Self =
        Self { version: SCOPE_GUARDS_VERSION, count: 0, reserved: Reserved::ZERO, guards: EMPTY_SLOTS };

    /// Each listed guard names a program, a config and an executor, and each slot after the list is
    /// zero.
    pub fn parse(bytes: &[u8]) -> Result<&Self, SpecError> {
        let guards: &Self = bytemuck::try_from_bytes(bytes).map_err(|_| SpecError::LengthMismatch)?;
        if guards.version != SCOPE_GUARDS_VERSION {
            return Err(SpecError::UnsupportedVersion);
        }

        let (listed, vacant) = guards.guards.split_at_checked(usize::from(guards.count)).ok_or(SpecError::BadIndex)?;
        let empty = Address::default();
        let named = listed.iter().all(|guard| {
            guard.program != empty && guard.config != empty && guard.executor != empty && guard.reserved.is_zero()
        });

        let empty_slots = EMPTY_SLOTS.get(..vacant.len()).ok_or(SpecError::BadIndex)?;
        if !guards.reserved.is_zero() || !named || bytes_of_slots(vacant) != bytes_of_slots(empty_slots) {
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
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod, Zeroable, Entry)]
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
    pub kind: Checked<ScopeKind, 1>,
    /// A nonzero address makes the registry enforce that scope instead of this one.
    pub follows: Address,
    pub guards: ScopeGuardsV3,
    /// The seconds that a version waits after its release before a step uses it. Zero is no wait.
    pub minimum_version_age_seconds: PodU64,
    /// The slots that a builder deploy waits before a step calls the builder, because the program
    /// data records a deploy only as a slot. Zero is no wait.
    pub minimum_builder_age_slots: PodU64,
}

impl ScopeHeader {
    pub fn check(&self) -> Result<(), SpecError> {
        if self.version != SCOPE_VERSION {
            return Err(SpecError::UnsupportedVersion);
        }

        self.lock()?;
        self.enforcement()?;
        self.kind()?;

        ScopeGuardsV3::parse(bytemuck::bytes_of(&self.guards)).map(drop)
    }

    pub fn lock(&self) -> Result<ScopeLock, SpecError> {
        self.lock.get()
    }

    #[inline]
    pub fn enforcement(&self) -> Result<Enforcement, SpecError> {
        self.enforcement.get()
    }

    #[inline]
    pub fn kind(&self) -> Result<ScopeKind, SpecError> {
        self.kind.get()
    }

    pub fn guards(&self) -> Result<&[GuardTarget], SpecError> {
        self.guards.guards()
    }

    /// The scope that this one follows, or `None` for a zero address.
    #[inline]
    pub fn follows(&self) -> Option<Address> {
        (self.follows != Address::default()).then_some(self.follows)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Pod, Zeroable, Entry)]
pub struct ScopeLimit {
    pub input: [u8; 32],
    pub value: [u8; 32],
    pub op: Checked<ScopeOp, 1>,
    pub value_type: Checked<ValueType, 2>,
    pub reserved: Reserved<1>,
}

impl ScopeLimit {
    pub fn op(&self) -> Result<ScopeOp, SpecError> {
        self.op.get()
    }

    pub fn value_type(&self) -> Result<ValueType, SpecError> {
        self.value_type.get()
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
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod, Zeroable, Entry)]
pub struct ScopeEntry {
    pub key: [u8; 32],
    #[text]
    pub rule: [u8; RULE_LEN],
    pub rule_len: u8,
    pub limit_count: u8,
    pub limits: [ScopeLimit; MAX_LIMITS],
    pub effect: Checked<EntryEffect, 1>,
    /// Pads the entry to a multiple of `TEXT_ALIGN`, so the rule of each entry stays aligned.
    pub reserved: Reserved<13>,
}

impl ScopeEntry {
    #[inline]
    pub fn rule(&self) -> Result<&str, SpecError> {
        let rule = length_prefixed(&self.rule, self.rule_len)?;
        if rule.is_empty() {
            return Err(SpecError::BadCode);
        }

        core::str::from_utf8(rule).map_err(|_| SpecError::BadCode)
    }

    pub fn limits(&self) -> Result<&[ScopeLimit], SpecError> {
        self.limits.get(..usize::from(self.limit_count)).ok_or(SpecError::BadCode)
    }

    pub fn effect(&self) -> Result<EntryEffect, SpecError> {
        self.effect.get()
    }

    #[inline]
    pub fn allows(&self) -> bool {
        self.effect == Checked::new(EntryEffect::Allow)
    }

    pub fn form(&self) -> Result<EntryForm<'_>, SpecError> {
        let limits = self.limits()?;

        Ok(match (self.effect()?, limits.is_empty()) {
            (EntryEffect::Allow, _) => EntryForm::Allow(limits),
            (EntryEffect::Restrict, false) => EntryForm::Limit(limits),
            (EntryEffect::Restrict, true) => EntryForm::Deny,
        })
    }

    /// The entry is in its one encoding: a rule with a zero tail, limits with known codes, zero in
    /// each limit slot after the last limit, a known effect, and zero reserved bytes.
    pub fn check(&self) -> Result<(), SpecError> {
        self.rule()?;
        self.effect()?;
        let (used, unused) = self.limits.split_at_checked(usize::from(self.limit_count)).ok_or(SpecError::BadCode)?;
        used.iter().try_for_each(ScopeLimit::check)?;

        match unused.iter().all(|limit| *limit == ScopeLimit::zeroed()) && self.reserved.is_zero() {
            true => Ok(()),
            false => Err(SpecError::NotCanonical),
        }
    }

    /// Every allow entry sorts before every restriction, so the scope check finds the restrictions
    /// with one search. Inside each group, the entries sort by key.
    #[inline]
    pub fn compare(&self, other: &Self) -> core::cmp::Ordering {
        self.effect
            .cmp(&other.effect)
            .then_with(|| self.key.cmp(&other.key))
            .then_with(|| self.limits.cmp(&other.limits))
            .then(self.limit_count.cmp(&other.limit_count))
    }
}

/// Where the entries start, after the discriminator, the header and the `u32` entry count.
pub const SCOPE_HEADER_LEN: usize = text_offset(8 + core::mem::size_of::<ScopeHeader>() + 4);
pub const SCOPE_ENTRY_LEN: usize = 536;
/// The most entries of a scope. A narrowing through the registry's builder reads every entry, at
/// about 190 compute units each, and reaches the 1.4 million of a transaction near 7,000 entries.
pub const MAX_SCOPE_ENTRIES: usize = 1024;
/// The most entries of a scope that one instruction creates, because one instruction grows a new
/// account by at most `ACCOUNT_GROWTH_PER_INSTRUCTION`. `create_own_scope` copies every default.
pub const MAX_NEW_SCOPE_ENTRIES: usize =
    (ACCOUNT_GROWTH_PER_INSTRUCTION - SCOPE_HEADER_LEN).div_euclid(SCOPE_ENTRY_LEN);
/// The most entries that one widening adds, because one instruction grows an account by at most
/// `ACCOUNT_GROWTH_PER_INSTRUCTION`.
pub const MAX_ADDED_SCOPE_ENTRIES: usize = ACCOUNT_GROWTH_PER_INSTRUCTION.div_euclid(SCOPE_ENTRY_LEN);

const _: () = {
    assert!(SCOPE_HEADER_LEN == 536);
    assert!(core::mem::offset_of!(ScopeHeader, kind) == 75);
    assert!(core::mem::offset_of!(ScopeHeader, minimum_version_age_seconds) == 508);
    assert!(core::mem::offset_of!(ScopeHeader, minimum_builder_age_slots) == 516);
    assert!(core::mem::size_of::<ScopeEntry>() == SCOPE_ENTRY_LEN);
    assert!(core::mem::align_of::<ScopeEntry>() == 1);
    assert!(core::mem::offset_of!(ScopeEntry, rule) == 32);
    assert!(core::mem::offset_of!(ScopeEntry, rule_len) == 248);
    assert!(core::mem::offset_of!(ScopeEntry, limit_count) == 249);
    assert!(core::mem::offset_of!(ScopeEntry, limits) == 250);
    assert!(core::mem::offset_of!(ScopeEntry, effect) == 522);
    assert!(core::mem::offset_of!(ScopeEntry, reserved) == 523);
    assert!(RULE_LEN == 216);
    assert!(MAX_NEW_SCOPE_ENTRIES == 18);
    assert!(MAX_ADDED_SCOPE_ENTRIES == 19);
    assert!(matches!(MAX_ADDED_SCOPE_ENTRIES.checked_sub(MAX_NEW_SCOPE_ENTRIES), Some(1)));
    assert!(MAX_NEW_SCOPE_ENTRIES <= MAX_SCOPE_ENTRIES);
    assert!(Cluster::Mainnet.scope_default_rules().len() <= MAX_NEW_SCOPE_ENTRIES);
    assert!(Cluster::Devnet.scope_default_rules().len() <= MAX_NEW_SCOPE_ENTRIES);
    assert!(core::mem::size_of::<ScopeLimit>() == 68);
};

/// The start of every wallet's own scope: its maximum message age and its entries.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod, Zeroable, Entry)]
pub struct ScopeDefaultsHeader {
    pub version: u8,
    pub reserved: Reserved<7>,
    pub maximum_age: PodU32,
}

const _: () = {
    assert!(SCOPE_DEFAULTS_HEADER_LEN == 24);
};

pub struct ScopeDefaults<'a> {
    pub header: &'a ScopeDefaultsHeader,
    pub entries: &'a [ScopeEntry],
}

impl<'a> ScopeDefaults<'a> {
    #[inline]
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
        if !entries.iter().all(ScopeEntry::allows) {
            return Err(SpecError::NotCanonical);
        }

        Ok(Self { header, entries })
    }
}

pub struct Scope<'a> {
    pub header: &'a ScopeHeader,
    pub entries: &'a [ScopeEntry],
}

impl<'a> Scope<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let scope = Self::read(bytes)?;
        scope.entries.iter().try_for_each(ScopeEntry::check)?;

        Ok(scope)
    }

    /// [`Self::parse`] without the check of each entry. The registry checks each entry when it writes
    /// the entry, so it reads its own accounts with this.
    #[inline]
    pub fn read(bytes: &'a [u8]) -> Result<Self, SpecError> {
        let region = Region::new(bytes);
        if region.slice(0, 8)? != SCOPE_DISCRIMINATOR {
            return Err(SpecError::WrongKind);
        }

        let header: &ScopeHeader = region.fixed(8)?;
        header.check()?;

        Ok(Self { header, entries: region.counted_tail(SCOPE_HEADER_LEN)? })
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

    /// `create_own_scope` writes `Own`, and every scope that existed before the field reads as
    /// `Indexed`. A third value fails the header check.
    #[test]
    fn the_scope_kinds_are_pinned_and_another_byte_is_refused() {
        assert_eq!([ScopeKind::Indexed.code(), ScopeKind::Own.code()], [0, 1]);
        assert!(ScopeKind::try_from(2).is_err());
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

    fn guard_target(program: u8, config: u8) -> GuardTarget {
        GuardTarget {
            program: Address([program; 32]),
            config: Address([config; 32]),
            executor: Address([0xee; 32]),
            executor_bump: 254,
            reserved: Reserved::ZERO,
        }
    }

    #[test]
    fn scope_guards_bytes_are_pinned_and_a_gap_or_a_fifth_guard_is_refused() {
        let target = guard_target(1, 2);
        let mut guards = ScopeGuardsV3 { version: SCOPE_GUARDS_VERSION, count: 1, ..ScopeGuardsV3::zeroed() };
        guards.guards[0] = target;
        let bytes = bytes_of(&guards).to_vec();
        assert_eq!(bytes.get(..9), Some(&[3, 1, 0, 0, 0, 0, 0, 0, 1][..]));
        assert_eq!(bytes.get(40..41), Some(&[2][..]));
        assert_eq!(bytes.get(72..73), Some(&[0xee][..]));
        assert_eq!(bytes.get(104..106), Some(&[254, 0][..]));
        assert!(ScopeGuardsV3::parse(&bytes).is_ok());

        let mut no_executor = guards;
        no_executor.guards[0].executor = Address::default();
        assert_eq!(ScopeGuardsV3::parse(bytes_of(&no_executor)).err(), Some(SpecError::NotCanonical));
        let mut target_reserved = bytes.clone();
        target_reserved[105] = 1;
        assert_eq!(ScopeGuardsV3::parse(&target_reserved).err(), Some(SpecError::NotCanonical));

        let gap = ScopeGuardsV3 { count: 0, ..guards };
        assert_eq!(ScopeGuardsV3::parse(bytes_of(&gap)).err(), Some(SpecError::NotCanonical));
        let fifth = ScopeGuardsV3 { count: 5, ..guards };
        assert_eq!(ScopeGuardsV3::parse(bytes_of(&fifth)).err(), Some(SpecError::BadIndex));
        let mut reserved = bytes.clone();
        reserved[2] = 1;
        assert_eq!(ScopeGuardsV3::parse(&reserved).err(), Some(SpecError::NotCanonical));

        let four = (1..=4).try_fold(ScopeGuardsV3::NONE, |list, program| list.with_added(guard_target(program, 9)));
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
        fn an_entry_of_each_effect_round_trips(restrict in any::<bool>(), key in any::<[u8; 32]>()) {
            let effect = if restrict { EntryEffect::Restrict } else { EntryEffect::Allow };
            let entry = ScopeEntry { key, effect: Checked::new(effect), ..organization_entry() };
            let bytes = scope_of(&entry);
            let scope = Scope::parse(&bytes).unwrap();

            prop_assert_eq!(scope.entries, &[entry][..]);
            prop_assert_eq!(scope.entries[0].effect(), Ok(effect));
        }

        #[test]
        fn adding_then_removing_a_guard_keeps_the_others_in_order(programs in proptest::collection::btree_set(1u8.., 1..=MAX_GUARDS), at in any::<prop::sample::Index>()) {
            let targets: Vec<GuardTarget> =
                programs.iter().map(|program| guard_target(*program, 1)).collect();
            let list = targets.iter().try_fold(ScopeGuardsV3::NONE, |list, guard| list.with_added(*guard)).unwrap();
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
            let _ = ScopeGuardsV3::parse(&bytes);
        }

        #[test]
        fn scope_guards_round_trip(targets in proptest::collection::vec((1u8.., 1u8..), 0..=MAX_GUARDS)) {
            let mut guards = ScopeGuardsV3 {
                version: SCOPE_GUARDS_VERSION,
                count: u8::try_from(targets.len()).unwrap(),
                ..ScopeGuardsV3::zeroed()
            };
            for (slot, (program, config)) in guards.guards.iter_mut().zip(&targets) {
                *slot = guard_target(*program, *config);
            }

            let parsed = ScopeGuardsV3::parse(bytes_of(&guards)).unwrap();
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
            minimum in any::<u64>(),
            builder_minimum in any::<u64>(),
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
                guards: ScopeGuardsV3::NONE,
                minimum_version_age_seconds: PodU64::new(minimum),
                minimum_builder_age_slots: PodU64::new(builder_minimum),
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
        let header = ScopeHeader { version: SCOPE_VERSION, guards: ScopeGuardsV3::NONE, ..ScopeHeader::zeroed() };
        let mut bytes = [SCOPE_DISCRIMINATOR.as_slice(), bytes_of(&header), &[0; 4]].concat();
        assert!(Scope::parse(&bytes).is_ok());
        bytes[8 + 74] = 2;

        assert!(Scope::parse(&bytes).is_err());
    }

    #[test]
    fn a_scope_header_refuses_an_unknown_kind_and_a_bad_guard_list() {
        let header = ScopeHeader { version: SCOPE_VERSION, guards: ScopeGuardsV3::NONE, ..ScopeHeader::zeroed() };
        let bytes = [SCOPE_DISCRIMINATOR.as_slice(), bytes_of(&header), &[0; 4]].concat();
        let mut own = bytes.clone();
        own[8 + 75] = 1;
        let mut unknown = bytes.clone();
        unknown[8 + 75] = 2;
        let mut guards = bytes.clone();
        guards[8 + 108] = 1;

        assert_eq!(Scope::parse(&own).map(|scope| scope.header.kind()).ok(), Some(Ok(ScopeKind::Own)));
        assert_eq!(Scope::parse(&unknown).err(), Some(SpecError::BadCode));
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
        let header = ScopeHeader { version: SCOPE_VERSION, guards: ScopeGuardsV3::NONE, ..ScopeHeader::zeroed() };

        [SCOPE_DISCRIMINATOR.as_slice(), bytes_of(&header), &1u32.to_le_bytes(), bytes_of(entry)].concat()
    }

    #[test]
    fn a_scope_refuses_an_entry_in_another_encoding() {
        let u64_type = ValueType { base: crate::BaseType::U64, array: false };
        let limit = ScopeLimit { value_type: Checked::new(u64_type), ..ScopeLimit::zeroed() };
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
        // The offsets count from `limits` at 128, so the effect byte is at 272.
        assert_eq!(edit(272, 2), Some(SpecError::BadCode));
        assert_eq!(edit(273, 1), Some(SpecError::NotCanonical));
        assert_eq!(edit(67, 1), Some(SpecError::NotCanonical));
        assert_eq!(edit(65, 0x7f), Some(SpecError::BadCode));
        assert_eq!(edit(66, 2), Some(SpecError::BadCode));
        assert_eq!(edit(68 + 65, 4), Some(SpecError::NotCanonical));
        assert_eq!(
            Scope::parse(&scope_of(&ScopeEntry { rule_len: 0, ..organization_entry() })).err(),
            Some(SpecError::BadCode)
        );
    }

    #[test]
    fn an_entry_reads_as_an_allow_a_limit_or_a_deny() {
        let limit = ScopeLimit {
            value_type: Checked::new(ValueType { base: crate::BaseType::U64, array: false }),
            ..ScopeLimit::zeroed()
        };
        let mut limited = ScopeEntry { limit_count: 1, ..organization_entry() };
        limited.limits[0] = limit;
        let restrict = Checked::new(EntryEffect::Restrict);

        assert_eq!(organization_entry().form(), Ok(EntryForm::Allow(&[])));
        assert_eq!(limited.form(), Ok(EntryForm::Allow(&[limit])));
        assert_eq!(ScopeEntry { effect: restrict, ..limited }.form(), Ok(EntryForm::Limit(&[limit])));
        assert_eq!(ScopeEntry { effect: restrict, ..organization_entry() }.form(), Ok(EntryForm::Deny));
        assert_eq!([EntryEffect::Allow.code(), EntryEffect::Restrict.code()], [0, 1]);
        assert!(EntryEffect::try_from(2).is_err());
    }

    /// The scope check finds the restrictions after the last allow entry, whatever their keys.
    #[test]
    fn every_allow_entry_sorts_before_every_restriction() {
        let low = ScopeEntry { key: [0; 32], effect: Checked::new(EntryEffect::Restrict), ..organization_entry() };
        let high = ScopeEntry { key: [0xff; 32], ..organization_entry() };

        assert!(high.compare(&low).is_lt());
        assert!(low.compare(&ScopeEntry { key: [1; 32], ..low }).is_lt());
    }

    /// Version 2 of the defaults holds 408-byte entries. An old account fails on its version
    /// before its length is read.
    #[test]
    fn an_account_of_the_408_byte_entries_fails_on_its_version() {
        assert_eq!((SCOPE_VERSION, SCOPE_DEFAULTS_VERSION, SCOPE_ENTRY_LEN), (7, 3, 536));

        let header = ScopeDefaultsHeader { version: 2, maximum_age: PodU32::new(300), ..Zeroable::zeroed() };
        let old = [SCOPE_DEFAULTS_DISCRIMINATOR.as_slice(), bytes_of(&header), &1u32.to_le_bytes(), &[0; 408]].concat();

        assert_eq!(ScopeDefaults::parse(&old).err(), Some(SpecError::UnsupportedVersion));
    }

    #[test]
    fn the_scope_defaults_refuse_a_restriction() {
        let header = ScopeDefaultsHeader {
            version: SCOPE_DEFAULTS_VERSION,
            maximum_age: PodU32::new(300),
            ..Zeroable::zeroed()
        };
        let defaults = |entry: &ScopeEntry| {
            [SCOPE_DEFAULTS_DISCRIMINATOR.as_slice(), bytes_of(&header), &1u32.to_le_bytes(), bytes_of(entry)].concat()
        };
        let deny = ScopeEntry { effect: Checked::new(EntryEffect::Restrict), ..organization_entry() };

        assert!(ScopeDefaults::parse(&defaults(&organization_entry())).is_ok());
        assert_eq!(ScopeDefaults::parse(&defaults(&deny)).err(), Some(SpecError::NotCanonical));
    }

    #[test]
    fn a_scope_refuses_a_count_that_differs_from_its_entries() {
        let header = ScopeHeader { version: SCOPE_VERSION, guards: ScopeGuardsV3::NONE, ..ScopeHeader::zeroed() };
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
