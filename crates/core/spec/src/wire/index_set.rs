//! A set of entries of one table, such as the private inputs of an implementation.

use core::marker::PhantomData;

use super::Index;
use crate::SpecError;

/// A set of indexes into the table that marker `M` names, one bit for each index below 64. The limits
/// keep each input table within 64 entries. Adding a later index fails, so no caller drops one.
pub struct IndexSet<M> {
    bits: u64,
    table: PhantomData<M>,
}

impl<M> IndexSet<M> {
    pub const EMPTY: Self = Self::from_bits(0);
    /// Every index that a set can hold.
    pub const ALL: Self = Self::from_bits(u64::MAX);

    /// The set whose bit `i` marks index `i`.
    pub const fn from_bits(bits: u64) -> Self {
        Self { bits, table: PhantomData }
    }

    pub const fn bits(self) -> u64 {
        self.bits
    }

    /// The first `count` indexes.
    pub fn all_below(count: usize) -> Result<Self, SpecError> {
        match count {
            64 => Ok(Self::ALL),
            _ => {
                let count = u32::try_from(count).map_err(|_| SpecError::BadIndex)?;
                let bit = 1u64.checked_shl(count).ok_or(SpecError::BadIndex)?;

                Ok(Self::from_bits(bit.saturating_sub(1)))
            }
        }
    }

    /// The set with `index` added. Fails with `BadIndex` for an index of 64 or more.
    pub fn with(self, index: Index<M>) -> Result<Self, SpecError> {
        let bit = 1u64.checked_shl(u32::from(u8::from(index))).ok_or(SpecError::BadIndex)?;

        Ok(Self::from_bits(self.bits | bit))
    }

    /// The set of each index in `indexes`.
    pub fn of(indexes: impl IntoIterator<Item = Index<M>>) -> Result<Self, SpecError> {
        indexes.into_iter().try_fold(Self::EMPTY, Self::with)
    }

    /// No set holds an index of 64 or more.
    pub fn contains(self, index: Index<M>) -> bool {
        self.bits.checked_shr(u32::from(u8::from(index))).is_some_and(|bits| bits & 1 == 1)
    }

    pub const fn union(self, other: Self) -> Self {
        Self::from_bits(self.bits | other.bits)
    }

    pub const fn difference(self, other: Self) -> Self {
        Self::from_bits(self.bits & !other.bits)
    }

    pub const fn is_empty(self) -> bool {
        self.bits == 0
    }

    /// Each index of the set, lowest first.
    pub fn iter(self) -> impl Iterator<Item = Index<M>> {
        let mut bits = self.bits;

        core::iter::from_fn(move || {
            let lowest = u8::try_from(bits.trailing_zeros()).ok().filter(|_| bits != 0)?;
            bits &= bits.wrapping_sub(1);

            Some(Index::new(lowest))
        })
    }

    /// Whether the set holds every index of `other`.
    pub const fn contains_all(self, other: Self) -> bool {
        self.bits & other.bits == other.bits
    }
}

impl<M> Clone for IndexSet<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for IndexSet<M> {}

impl<M> Default for IndexSet<M> {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl<M> PartialEq for IndexSet<M> {
    fn eq(&self, other: &Self) -> bool {
        self.bits == other.bits
    }
}

impl<M> Eq for IndexSet<M> {}

impl<M> core::fmt::Debug for IndexSet<M> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "IndexSet({:#b})", self.bits)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::wire::Inputs;

    #[test]
    fn an_index_past_the_last_bit_fails() {
        assert_eq!(IndexSet::<Inputs>::EMPTY.with(Index::new(64)), Err(SpecError::BadIndex));
        assert!(!IndexSet::<Inputs>::ALL.contains(Index::new(64)));
        assert_eq!(IndexSet::<Inputs>::all_below(64), Ok(IndexSet::ALL));
        assert_eq!(IndexSet::<Inputs>::all_below(65), Err(SpecError::BadIndex));
    }

    proptest! {
        #[test]
        fn a_set_holds_what_was_added(indexes in proptest::collection::vec(0u8..64, 0..8), other in 0u8..64) {
            let set = IndexSet::<Inputs>::of(indexes.iter().copied().map(Index::new)).unwrap();

            prop_assert!(indexes.iter().all(|index| set.contains(Index::new(*index))));
            prop_assert!(set.iter().map(u8::from).eq(indexes.iter().copied().collect::<std::collections::BTreeSet<_>>()));
            prop_assert_eq!(set.contains(Index::new(other)), indexes.contains(&other));

            let below = IndexSet::<Inputs>::all_below(usize::from(other)).unwrap();

            prop_assert!(!below.contains(Index::new(other)));
            prop_assert!(IndexSet::all_below(64).unwrap().contains_all(set));
        }
    }
}
