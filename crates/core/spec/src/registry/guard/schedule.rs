//! The actions that a wallet schedules under a scope. They follow the counter document in the
//! counter's tail, one entry after another. The tail grows by an entry when the wallet schedules an
//! action, and shrinks by it when the action runs or the schedule is cancelled. A schedule has no
//! end, and a counter holds at most [`MAX_SCHEDULES`].
//!
//! An entry is a [`ScheduleHeadV1`], then `action_len` bytes of the stated action: the version
//! accounts of its interface and implementation, then its intent ([`Versioned`]).

use bytemuck::{Pod, Zeroable};

use crate::invocation::cursor::ByteCursor;
use crate::wire::{PodU16, PodU64, Reserved};
use crate::{Entry, IntentVersions, SpecError, Versioned};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct ScheduleHeadV1 {
    /// When the wallet scheduled the action, in unix seconds. The delay counts from this time.
    pub scheduled_at: PodU64,
    pub action_len: PodU16,
    pub reserved: Reserved<6>,
}

pub const SCHEDULE_HEAD_LEN: usize = core::mem::size_of::<ScheduleHeadV1>();

/// The most entries that a counter holds. A cancel walks up to every entry, at up to about 94 compute
/// units each, so 256 keep the walk of any cancel under about 25,000 units.
pub const MAX_SCHEDULES: usize = 256;

const _: () = assert!(SCHEDULE_HEAD_LEN == 16);
const _: () = assert!(core::mem::align_of::<ScheduleHeadV1>() == 1);
const _: () = assert!(core::mem::offset_of!(ScheduleHeadV1, action_len) == 8);

impl ScheduleHeadV1 {
    /// The head of an entry for `action`, which must fit a `u16` length.
    pub fn new(scheduled_at: u64, action: &[u8]) -> Result<Self, SpecError> {
        let action_len = u16::try_from(action.len()).map_err(|_| SpecError::OutOfBounds)?;

        Ok(Self {
            scheduled_at: PodU64::new(scheduled_at),
            action_len: PodU16::new(action_len),
            reserved: Reserved::ZERO,
        })
    }
}

/// One entry, borrowed from the schedule bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduledAction<'a> {
    pub head: &'a ScheduleHeadV1,
    /// The stated action. The guard checked that it parses before it stored it.
    pub action: &'a [u8],
}

impl ScheduledAction<'_> {
    pub fn scheduled_at(&self) -> u64 {
        self.head.scheduled_at.get()
    }

    /// The bytes of the entry, its head included.
    pub fn entry_len(&self) -> usize {
        SCHEDULE_HEAD_LEN.saturating_add(self.action.len())
    }

    /// Whether the entry holds `action`: the same version accounts, then the same intent.
    pub fn states(&self, action: &Versioned<'_>) -> bool {
        self.action.split_first_chunk::<64>().is_some_and(|(versions, intent)| {
            versions == bytemuck::bytes_of(&action.versions) && intent == action.bytes
        })
    }

    /// Whether the entry's action names the version accounts `versions`.
    pub fn names(&self, versions: &IntentVersions) -> bool {
        self.action.first_chunk::<64>().is_some_and(|named| named == bytemuck::bytes_of(versions))
    }
}

/// The schedule bytes of a counter: its tail after the counter document.
#[derive(Clone, Copy, Debug)]
pub struct Schedules<'a> {
    bytes: &'a [u8],
}

impl<'a> Schedules<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Each entry in order. A malformed entry ends the walk with its error.
    pub fn iter(&self) -> ScheduleEntries<'a> {
        ScheduleEntries { rest: self.bytes }
    }

    /// Whether a new entry of `action` fits: no entry states it, and fewer than [`MAX_SCHEDULES`]
    /// entries wait. One walk finds both.
    pub fn admission(&self, action: &Versioned<'_>) -> Result<Admission, SpecError> {
        let mut count = 0usize;

        for entry in self.iter() {
            if entry?.states(action) {
                return Ok(Admission::AlreadyScheduled);
            }

            count = count.saturating_add(1);
        }

        Ok(match count < MAX_SCHEDULES {
            true => Admission::Open,
            false => Admission::Full,
        })
    }

    /// The start of the first entry that states `action`, and its removal.
    fn locate(&self, action: &Versioned<'_>) -> Result<Option<Located>, SpecError> {
        let mut start = 0usize;

        for entry in self.iter() {
            let entry = entry?;

            if entry.states(action) {
                return Ok(Some(Located {
                    start,
                    removed: Removed { scheduled_at: entry.scheduled_at(), len: entry.entry_len() },
                }));
            }

            start = start.checked_add(entry.entry_len()).ok_or(SpecError::OutOfBounds)?;
        }

        Ok(None)
    }
}

/// Whether a counter takes a new entry of an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Open,
    AlreadyScheduled,
    Full,
}

pub struct ScheduleEntries<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for ScheduleEntries<'a> {
    type Item = Result<ScheduledAction<'a>, SpecError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }

        let mut cursor = ByteCursor::new(self.rest, SpecError::Truncated);
        let entry = cursor.fixed::<ScheduleHeadV1>().and_then(|head| match head.reserved.is_zero() {
            true => Ok(ScheduledAction { head, action: cursor.take(usize::from(head.action_len.get()))? }),
            false => Err(SpecError::NotCanonical),
        });
        self.rest = match entry {
            Ok(_) => cursor.rest(),
            Err(_) => &[],
        };

        Some(entry)
    }
}

/// What a removal freed: the entry's schedule time and its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Removed {
    pub scheduled_at: u64,
    pub len: usize,
}

struct Located {
    start: usize,
    removed: Removed,
}

/// Removes the first entry that states `action`. The entries after it move up, so the last
/// `removed.len` bytes of `bytes` are free.
pub fn remove(bytes: &mut [u8], action: &Versioned<'_>) -> Result<Option<Removed>, SpecError> {
    let Some(Located { start, removed }) = Schedules::new(bytes).locate(action)? else { return Ok(None) };
    let from = bytes.get_mut(start..).filter(|from| from.len() >= removed.len).ok_or(SpecError::OutOfBounds)?;
    from.copy_within(removed.len.., 0);

    Ok(Some(removed))
}

/// Removes each entry whose action names `versions`, and returns the bytes that it freed. The kept
/// entries move up in order, so the last freed bytes of `bytes` are free.
pub fn remove_versions(bytes: &mut [u8], versions: &IntentVersions) -> Result<usize, SpecError> {
    let mut read = 0usize;
    let mut kept = 0usize;
    while let Some(rest) = bytes.get(read..).filter(|rest| !rest.is_empty()) {
        let entry = Schedules::new(rest).iter().next().ok_or(SpecError::Truncated)??;
        let (len, removed) = (entry.entry_len(), entry.names(versions));
        let end = read.checked_add(len).ok_or(SpecError::OutOfBounds)?;

        if !removed {
            bytes.copy_within(read..end, kept);
            kept = kept.checked_add(len).ok_or(SpecError::OutOfBounds)?;
        }

        read = end;
    }

    Ok(read.saturating_sub(kept))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use proptest::prelude::*;

    use super::*;
    use crate::{Address, IntentVersions};

    fn versions(seed: u8) -> IntentVersions {
        IntentVersions { interface: Address([seed; 32]), implementation: Address([seed.wrapping_add(1); 32]) }
    }

    fn entry(scheduled_at: u64, action: &[u8]) -> Vec<u8> {
        [bytemuck::bytes_of(&ScheduleHeadV1::new(scheduled_at, action).unwrap()), action].concat()
    }

    fn stated(seed: u8, intent: &[u8]) -> Vec<u8> {
        Versioned { versions: versions(seed), bytes: intent }.to_vec()
    }

    #[test]
    fn the_head_bytes_are_pinned() {
        let head = ScheduleHeadV1::new(0x0102, &[0; 0x0304]).unwrap();

        assert_eq!(bytemuck::bytes_of(&head), [2, 1, 0, 0, 0, 0, 0, 0, 4, 3, 0, 0, 0, 0, 0, 0]);
        assert!(ScheduleHeadV1::new(0, &[0; 65_536]).is_err());
    }

    #[test]
    fn an_entry_states_only_its_own_versions_and_intent() {
        let bytes = entry(5, &stated(1, b"send"));
        let schedules = Schedules::new(&bytes);
        let admission =
            |seed: u8, intent: &[u8]| schedules.admission(&Versioned { versions: versions(seed), bytes: intent });

        assert_eq!(admission(1, b"send"), Ok(Admission::AlreadyScheduled));
        assert_eq!(admission(2, b"send"), Ok(Admission::Open));
        assert_eq!(admission(1, b"sen"), Ok(Admission::Open));
        assert_eq!(admission(1, b"sendx"), Ok(Admission::Open));
    }

    #[test]
    fn a_counter_takes_no_entry_past_the_most_schedules() {
        let full: Vec<u8> =
            (0..MAX_SCHEDULES).flat_map(|at| entry(u64::try_from(at).unwrap(), &stated(1, &[0]))).collect();
        let short = &full[SCHEDULE_HEAD_LEN + 65..];
        let other = Versioned { versions: versions(2), bytes: b"send" };

        assert_eq!(Schedules::new(&full).admission(&other), Ok(Admission::Full));
        assert_eq!(Schedules::new(short).admission(&other), Ok(Admission::Open));
        assert_eq!(
            Schedules::new(&full).admission(&Versioned { versions: versions(1), bytes: &[0] }),
            Ok(Admission::AlreadyScheduled)
        );
    }

    #[test]
    fn a_removal_moves_the_later_entries_up() {
        let [first, second, third] = [stated(1, b"a"), stated(2, b"bb"), stated(3, b"ccc")];
        let mut bytes = [entry(1, &first), entry(2, &second), entry(3, &third)].concat();
        let len = bytes.len();
        let removed = remove(&mut bytes, &Versioned::parse(&second).unwrap()).unwrap();

        assert_eq!(removed, Some(Removed { scheduled_at: 2, len: SCHEDULE_HEAD_LEN + second.len() }));
        bytes.truncate(len - SCHEDULE_HEAD_LEN - second.len());
        assert_eq!(bytes, [entry(1, &first), entry(3, &third)].concat());
        assert_eq!(remove(&mut bytes, &Versioned::parse(&second).unwrap()), Ok(None));
    }

    #[test]
    fn a_removal_by_versions_takes_each_entry_of_the_pair_and_keeps_the_order() {
        let [first, second, third] = [stated(1, b"a"), stated(2, b"bb"), stated(1, b"ccc")];
        let mut bytes = [entry(1, &first), entry(2, &second), entry(3, &third)].concat();
        let len = bytes.len();
        let freed = remove_versions(&mut bytes, &versions(1)).unwrap();

        assert_eq!(freed, 2 * SCHEDULE_HEAD_LEN + first.len() + third.len());
        bytes.truncate(len - freed);
        assert_eq!(bytes, entry(2, &second));
        assert_eq!(remove_versions(&mut bytes, &versions(1)), Ok(0));
        assert_eq!(remove_versions(&mut bytes, &versions(2)), Ok(bytes.len()));
    }

    #[test]
    fn a_malformed_entry_ends_the_walk_with_its_error() {
        let action = stated(1, b"a");
        let mut reserved = entry(1, &action);
        reserved[10] = 1;
        let truncated = entry(1, &action)[..20].to_vec();

        assert_eq!(Schedules::new(&reserved).iter().collect::<Vec<_>>(), [Err(SpecError::NotCanonical)]);
        assert_eq!(Schedules::new(&truncated).iter().collect::<Vec<_>>(), [Err(SpecError::Truncated)]);
        assert_eq!(Schedules::new(&[0; 3]).iter().collect::<Vec<_>>(), [Err(SpecError::Truncated)]);
    }

    proptest! {
        #[test]
        fn reading_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..2_048), seed in any::<u8>()) {
            let action = stated(seed, b"intent");
            let action = Versioned::parse(&action).unwrap();
            let _ = Schedules::new(&bytes).iter().count();
            let _ = Schedules::new(&bytes).admission(&action);
            let mut copy = bytes.clone();
            let _ = remove(&mut copy, &action);
            let mut copy = bytes.clone();
            let _ = remove_versions(&mut copy, &versions(seed));
        }

        #[test]
        fn valid_entries_round_trip(
            entries in proptest::collection::vec((any::<u64>(), any::<u8>(), proptest::collection::vec(any::<u8>(), 0..300)), 0..12),
        ) {
            let actions: Vec<(u64, Vec<u8>)> =
                entries.iter().map(|(at, seed, intent)| (*at, stated(*seed, intent))).collect();
            let bytes: Vec<u8> = actions.iter().flat_map(|(at, action)| entry(*at, action)).collect();
            let read: Vec<(u64, Vec<u8>)> = Schedules::new(&bytes)
                .iter()
                .map(|entry| entry.map(|entry| (entry.scheduled_at(), entry.action.to_vec())))
                .collect::<Result<_, _>>()
                .unwrap();

            prop_assert_eq!(read, actions);
        }
    }
}
