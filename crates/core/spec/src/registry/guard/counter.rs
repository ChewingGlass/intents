//! The guard's state for one wallet under one scope: the holdings at the start of the open `execute`
//! call, the debts of the spending limits, the cooldown stamps and the scheduled intents. Each table
//! has as many slots as its limit, and the counts never change, so the hooks change slots in place.
//! The held debts and the used stamps fill a prefix of their tables, so a scan stops at the first
//! free slot and costs as much as the slots in use.

use bytemuck::{Pod, Zeroable};

use super::codes::{CallPhase, CloseAuthority, DebtSlot, TokenKind};
use crate::limits::{GUARD_MINT_RULES, GUARD_SCHEDULED, GUARD_TIMING_RULES, GUARD_TRACKED};
use crate::wire::document::{CheckedPart, DocumentView};
use crate::wire::{Checked, DocumentHeaderV1, PodU64, Reserved};
use crate::{document, Address, Entry, SpecError, Table};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct HoldingV1 {
    pub mint: Address,
    pub lamports: PodU64,
    pub tokens: PodU64,
    pub delegate: Address,
    pub allowance: PodU64,
    pub token_kind: Checked<TokenKind, 1>,
    pub closes: Checked<CloseAuthority, 1>,
    pub reserved: Reserved<6>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct DebtV1 {
    pub mint: Address,
    pub at: PodU64,
    pub amount: PodU64,
    pub slot: Checked<DebtSlot, 1>,
    pub reserved: Reserved<7>,
}

/// A cooldown stamp. A zero key marks a free slot.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct StampV1 {
    pub key: [u8; 32],
    pub at: PodU64,
}

/// A scheduled intent digest. A zero key marks a free slot.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct ScheduledV1 {
    pub key: [u8; 32],
    pub at: PodU64,
    pub expires: PodU64,
}

impl DebtV1 {
    /// Whether the slot holds a debt of `mint`.
    pub fn holds(&self, mint: &Address) -> bool {
        self.slot.get() == Ok(DebtSlot::Held) && self.mint == *mint
    }

    pub fn is_free(&self) -> bool {
        self.slot.get() != Ok(DebtSlot::Held)
    }
}

impl ScheduledV1 {
    pub fn is_expired(&self, now: u64) -> bool {
        self.expires.get() <= now
    }
}

/// The state of the guard for one wallet under one scope.
#[document(kind = GuardCounter, stored)]
pub struct GuardCounterDoc {
    pub header: DocumentHeaderV1,
    pub version: u8,
    pub phase: Checked<CallPhase, 1>,
    pub step_count: u8,
    pub scope: Address,
    pub wallet: Address,
    pub tracked_hash: [u8; 32],
    pub slot: PodU64,
    /// The principal's holdings in the principal and in each tracked account, in claim order.
    #[table(max = GUARD_TRACKED, held)]
    pub holdings: Table<HoldingV1>,
    #[table(max = GUARD_MINT_RULES)]
    pub debts: Table<DebtV1>,
    #[table(max = GUARD_TIMING_RULES)]
    pub cooldowns: Table<StampV1>,
    #[table(max = GUARD_SCHEDULED)]
    pub scheduled: Table<ScheduledV1>,
    pub reserved: Reserved<5>,
}

/// A guard counter, borrowed from its bytes.
pub type GuardCounter<'a> = DocumentView<'a, GuardCounterDoc>;

/// The bytes of a counter: the fixed part and a full table of each kind.
pub const GUARD_COUNTER_LEN: usize = core::mem::size_of::<GuardCounterDoc>()
    + GUARD_TRACKED * core::mem::size_of::<HoldingV1>()
    + GUARD_MINT_RULES * core::mem::size_of::<DebtV1>()
    + GUARD_TIMING_RULES * core::mem::size_of::<StampV1>()
    + GUARD_SCHEDULED * core::mem::size_of::<ScheduledV1>();

/// The counter fits an account that a program creates, with its 8-byte discriminator and a
/// `u32` length.
const _: () = assert!(GUARD_COUNTER_LEN + 12 <= 10_240);
const _: () = assert!(core::mem::size_of::<HoldingV1>() == 96);
const _: () = assert!(core::mem::size_of::<DebtV1>() == 56);
const _: () = assert!(core::mem::size_of::<StampV1>() == 40);
const _: () = assert!(core::mem::size_of::<ScheduledV1>() == 48);

impl CheckedPart for GuardCounterDoc {
    /// Each table holds a slot for each entry that its limit allows.
    fn validate(counter: &GuardCounter<'_>) -> Result<(), SpecError> {
        counter.check_layout()?;
        let fixed = counter.fixed();
        let full = usize::from(fixed.holdings.count()) == GUARD_TRACKED
            && usize::from(fixed.debts.count()) == GUARD_MINT_RULES
            && usize::from(fixed.cooldowns.count()) == GUARD_TIMING_RULES
            && usize::from(fixed.scheduled.count()) == GUARD_SCHEDULED;

        match full && fixed.version == super::GUARD_CONFIG_VERSION && fixed.phase.get().is_ok() {
            true => Ok(()),
            false => Err(SpecError::NotCanonical),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec;

    use super::*;
    use crate::wire::{describe, Builder, DocumentMut};

    const SNAPSHOT: &str = include_str!("counter_layout.txt");
    const SNAPSHOT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/registry/guard/counter_layout.txt");

    fn counter() -> std::vec::Vec<u8> {
        Builder::<GuardCounterDoc> {
            version: super::super::GUARD_CONFIG_VERSION,
            phase: Checked::new(CallPhase::Idle),
            step_count: 0,
            scope: Address([1; 32]),
            wallet: Address([2; 32]),
            tracked_hash: [0; 32],
            slot: PodU64::new(0),
            holdings: &vec![HoldingV1::zeroed(); GUARD_TRACKED],
            debts: &vec![DebtV1::zeroed(); GUARD_MINT_RULES],
            cooldowns: &vec![StampV1::zeroed(); GUARD_TIMING_RULES],
            scheduled: &vec![ScheduledV1::zeroed(); GUARD_SCHEDULED],
            pool: &[],
        }
        .build()
        .unwrap()
    }

    #[test]
    fn a_counter_holds_a_full_table_of_each_kind() {
        let bytes = counter();

        assert_eq!(bytes.len(), GUARD_COUNTER_LEN);
        assert!(GuardCounter::parse(&bytes).is_ok());
    }

    #[test]
    fn the_parts_of_a_counter_change_in_place() {
        let mut bytes = counter();
        let mut stored = DocumentMut::<GuardCounterDoc>::read(&mut bytes).unwrap();
        let parts = stored.parts().unwrap();
        parts.fixed.step_count = 3;
        if let Some(debt) = parts.debts.first_mut() {
            debt.amount = PodU64::new(9);
        }
        parts.scheduled.last_mut().unwrap().key = [4; 32];

        let view = GuardCounter::parse(&bytes).unwrap();
        assert_eq!(view.fixed().step_count, 3);
        assert_eq!(view.debts().unwrap().first().map(|debt| debt.amount.get()), Some(9));
        assert_eq!(view.scheduled().unwrap().last().map(|entry| entry.key), Some([4; 32]));
    }

    #[test]
    fn the_layout_matches_its_snapshot() {
        assert_eq!(
            describe(GuardCounterDoc::LAYOUT),
            SNAPSHOT,
            "after a deliberate change, run `cargo test -p intents-spec -- --ignored bless`"
        );
    }

    #[test]
    #[ignore = "writes the layout snapshot"]
    fn bless_the_layout_snapshot() {
        std::fs::write(SNAPSHOT_PATH, describe(GuardCounterDoc::LAYOUT)).unwrap();
    }

    proptest::proptest! {
        #[test]
        fn parsing_never_panics(bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..12_000)) {
            let _ = GuardCounter::parse(&bytes).map(|counter| (counter.holdings(), counter.debts(), counter.scheduled()));
            let _ = GuardCounter::parse_stored(&bytes).map(|counter| counter.cooldowns());
            let mut copy = bytes.clone();
            let _ = DocumentMut::<GuardCounterDoc>::read(&mut copy).map(|mut stored| stored.parts().is_ok());
        }

        #[test]
        fn a_valid_counter_round_trips(
            step_count in proptest::prelude::any::<u8>(),
            slot in proptest::prelude::any::<u64>(),
            debts in proptest::collection::vec(proptest::prelude::any::<u64>(), GUARD_MINT_RULES),
            keys in proptest::collection::vec(proptest::prelude::any::<u8>(), GUARD_SCHEDULED),
        ) {
            let mut bytes = counter();
            let mut stored = DocumentMut::<GuardCounterDoc>::read(&mut bytes).unwrap();
            let parts = stored.parts().unwrap();
            parts.fixed.step_count = step_count;
            parts.fixed.slot = PodU64::new(slot);
            parts.debts.iter_mut().zip(&debts).for_each(|(debt, amount)| debt.amount = PodU64::new(*amount));
            parts.scheduled.iter_mut().zip(&keys).for_each(|(entry, key)| entry.key = [*key; 32]);

            let view = GuardCounter::parse(&bytes).unwrap();
            proptest::prop_assert_eq!(view.fixed().step_count, step_count);
            proptest::prop_assert_eq!(view.fixed().slot.get(), slot);
            let read: std::vec::Vec<u64> = view.debts().unwrap().iter().map(|debt| debt.amount.get()).collect();
            proptest::prop_assert_eq!(read, debts);
            let read: std::vec::Vec<[u8; 32]> = view.scheduled().unwrap().iter().map(|entry| entry.key).collect();
            proptest::prop_assert_eq!(read, keys.iter().map(|key| [*key; 32]).collect::<std::vec::Vec<_>>());
        }
    }
}
