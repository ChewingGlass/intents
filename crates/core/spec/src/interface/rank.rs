//! The rank rule (`DESIGN.md`, 4.21). A client ranks routes by the value that each route's quote
//! gives one input. One input at most states a rank. It is a `u64` that a read fills, and its rank
//! agrees with the postcondition that it bounds: an inflow's `min` ranks higher, and an outflow's
//! `max` ranks lower. The spec and the compiler both check it with [`rank_faults`].

use super::entries::Rank;
use crate::{BaseType, Index, Movement, PostConditionV1, ValueRef, ValueType};

/// An input that states a rank, as the rule reads it.
#[derive(Clone, Copy, Debug)]
pub struct RankedInput {
    pub position: u8,
    pub rank: Rank,
    pub value_type: ValueType,
    pub filled_by_read: bool,
    /// The rank that the postcondition that the input bounds gives, or `None` when it bounds none.
    pub bound_rank: Option<Rank>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankFault {
    /// The input is not a `u64` that a read fills.
    NotAReadU64,
    /// The input bounds no inflow `min` for a higher rank, or no outflow `max` for a lower one.
    Direction,
    /// An earlier input states a rank.
    SecondRank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RankFinding {
    pub position: u8,
    pub fault: RankFault,
}

/// The first fault of each ranked input, in order.
pub fn rank_faults<I: IntoIterator<Item = RankedInput>>(ranked: I) -> impl Iterator<Item = RankFinding> {
    let u64_type = ValueType { base: BaseType::U64, array: false };

    ranked.into_iter().enumerate().filter_map(move |(earlier, input)| {
        let fault = if input.value_type != u64_type || !input.filled_by_read {
            RankFault::NotAReadU64
        } else if input.bound_rank != Some(input.rank) {
            RankFault::Direction
        } else if earlier > 0 {
            RankFault::SecondRank
        } else {
            return None;
        };

        Some(RankFinding { position: input.position, fault })
    })
}

/// The rank that the bound of input `position` in `conditions` gives: higher for an inflow's
/// `min`, lower for an outflow's `max`.
pub fn bound_rank(conditions: &[PostConditionV1], position: u8) -> Option<Rank> {
    let input = ValueRef::Input(Index::new(position));

    conditions.iter().find_map(|condition| {
        let check = condition.decode().ok()?;
        let bounds =
            |movement: Option<Movement<ValueRef, ValueRef>>| movement.is_some_and(|bound| bound.amount == input);

        match (bounds(check.inflow()), bounds(check.outflow())) {
            (true, _) => Some(Rank::Higher),
            (false, true) => Some(Rank::Lower),
            (false, false) => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Check;

    const U64: ValueType = ValueType { base: BaseType::U64, array: false };

    fn ranked(position: u8, rank: Rank, bound_rank: Option<Rank>) -> RankedInput {
        RankedInput { position, rank, value_type: U64, filled_by_read: true, bound_rank }
    }

    fn faults(inputs: &[RankedInput]) -> Vec<RankFinding> {
        rank_faults(inputs.iter().copied()).collect()
    }

    #[test]
    fn a_rank_is_one_u64_that_a_read_fills_and_that_agrees_with_its_bound() {
        let higher = ranked(4, Rank::Higher, Some(Rank::Higher));
        assert_eq!(faults(&[higher]), []);

        let unfilled = RankedInput { filled_by_read: false, ..higher };
        let address = RankedInput { value_type: ValueType { base: BaseType::Address, array: false }, ..higher };
        let wrong = ranked(4, Rank::Lower, Some(Rank::Higher));
        let unbound = ranked(4, Rank::Higher, None);
        let fault = |input| faults(&[input]).first().map(|finding| finding.fault);

        assert_eq!(fault(unfilled), Some(RankFault::NotAReadU64));
        assert_eq!(fault(address), Some(RankFault::NotAReadU64));
        assert_eq!(fault(wrong), Some(RankFault::Direction));
        assert_eq!(fault(unbound), Some(RankFault::Direction));

        let second = ranked(5, Rank::Lower, Some(Rank::Lower));
        assert_eq!(faults(&[higher, second]), [RankFinding { position: 5, fault: RankFault::SecondRank }]);
    }

    #[test]
    fn an_inflow_min_ranks_higher_and_an_outflow_max_lower() {
        let input = |index| ValueRef::Input(Index::new(index));
        let outflow = |max| PostConditionV1::new(Check::Outflow { from: input(0), mint: input(1), max: input(max) });
        let inflow = |min| PostConditionV1::new(Check::Inflow { to: input(0), mint: input(1), min: input(min) });
        let delegates = |max| {
            PostConditionV1::new(Check::Delegates { from: input(0), mint: input(1), to: input(2), max: input(max) })
        };
        let conditions = [outflow(3), inflow(4)];

        assert_eq!(bound_rank(&conditions, 3), Some(Rank::Lower));
        assert_eq!(bound_rank(&conditions, 4), Some(Rank::Higher));
        assert_eq!(bound_rank(&conditions, 0), None);
        assert_eq!(bound_rank(&[delegates(3)], 3), None);
    }
}
