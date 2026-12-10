//! The rank rule (`DESIGN.md`, 4.21). A client ranks routes by the value that each route's quote
//! gives one input. One input at most states a rank. It is a `u64` that a read fills, and its rank
//! agrees with the postcondition that it bounds: an inflow's `min` ranks higher, and an outflow's
//! `max` ranks lower. The spec and the compiler both check it with [`rank_faults`].

use super::wire::Rank;
use crate::{BaseType, CheckKind, PostConditionV1, ValueRef, ValueSource, ValueType};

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
    let input = ValueRef { source: ValueSource::Input, index: position };

    conditions.iter().find_map(|condition| {
        let kind = CheckKind::try_from(condition.check).ok()?;
        let amount = condition.args.get(kind.amount_arg()?).copied()?;

        if ValueRef::try_from(amount).ok()? != input {
            return None;
        }

        match kind {
            CheckKind::Inflow => Some(Rank::Higher),
            CheckKind::Outflow => Some(Rank::Lower),
            CheckKind::Delegates
            | CheckKind::NoOtherOutflows
            | CheckKind::InvokesOnly
            | CheckKind::NoDelegate
            | CheckKind::Closes => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ValueRefV1;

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
        let input = |index| ValueRefV1 { source: ValueSource::Input.into(), index };
        let condition = |check: CheckKind, amount| PostConditionV1 {
            check: check.into(),
            args: [input(0), input(1), input(amount)],
            ..PostConditionV1::default()
        };
        let conditions = [condition(CheckKind::Outflow, 3), condition(CheckKind::Inflow, 4)];

        assert_eq!(bound_rank(&conditions, 3), Some(Rank::Lower));
        assert_eq!(bound_rank(&conditions, 4), Some(Rank::Higher));
        assert_eq!(bound_rank(&conditions, 0), None);
        assert_eq!(bound_rank(&[condition(CheckKind::Delegates, 3)], 3), None);
    }
}
