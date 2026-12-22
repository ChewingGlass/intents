use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use crate::values::counts::Counts;
use crate::wire::code::wire_code;
use crate::wire::{Checked, ImplementationAddresses, Range, Zero, Zero2, Zero4, Zero6};
use crate::{SpecError, ValueRef};

wire_code! {
    pub enum CheckKind {
        Outflow = 1,
        Inflow = 2,
        NoOtherOutflows = 3,
        /// Only an implementation can state it, because an interface names no programs.
        InvokesOnly = 4,
        /// The owner's token accounts of a mint have the delegate, for at most an amount.
        Delegates = 5,
        /// The owner's token accounts of a mint have no delegate.
        NoDelegate = 6,
        /// `from`'s token accounts of the mint close in the span. Each ends with no lamports, so it
        /// holds nothing, and its lamports go to `from`. `args` are `from` and `mint`.
        Closes = 7,
    }
}

/// A postcondition's check with its values. The spec decodes a [`PostConditionV1`] as
/// `Check<ValueRef, ValueRef>`, and the engine resolves it as `Check<Address, u128>`. `A` is an
/// address and `N` is an amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check<A, N> {
    Outflow {
        from: A,
        mint: A,
        max: N,
    },
    Inflow {
        to: A,
        mint: A,
        min: N,
    },
    NoOtherOutflows {
        from: A,
    },
    /// Every top-level instruction invokes a program of `programs`, a range of the implementation's
    /// addresses table. No account state shows it.
    InvokesOnly {
        programs: Range<ImplementationAddresses>,
    },
    /// After the span, each of `from`'s token accounts of `mint` names `to` as its delegate, for at
    /// most `max`. It is the one authority change that rule 3 then allows on those accounts.
    Delegates {
        from: A,
        mint: A,
        to: A,
        max: N,
    },
    /// After the span, no token account of `from` of `mint` has a delegate.
    NoDelegate {
        from: A,
        mint: A,
    },
    /// Each token account of `from` of `mint` closes in the span, and its lamports go to `from`.
    Closes {
        from: A,
        mint: A,
    },
}

/// A bound on what an outflow, an inflow or a delegation moves of what `owner` holds of `mint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Movement<A, N> {
    pub owner: A,
    pub mint: A,
    pub amount: N,
}

/// What `owner` holds of `mint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holding<A> {
    pub owner: A,
    pub mint: A,
}

/// The delegate that a `delegates` or a `noDelegate` requires on a holding. `None` requires no
/// delegate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DelegateRule<A, N> {
    pub holding: Holding<A>,
    pub delegate: Option<Allowance<A, N>>,
}

/// A delegate `to` that may take at most `max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowance<A, N> {
    pub to: A,
    pub max: N,
}

impl<A: Copy, N> Movement<A, N> {
    pub fn holding(&self) -> Holding<A> {
        Holding { owner: self.owner, mint: self.mint }
    }
}

impl<A: Copy, N: Copy> Check<A, N> {
    pub fn kind(&self) -> CheckKind {
        match self {
            Self::Outflow { .. } => CheckKind::Outflow,
            Self::Inflow { .. } => CheckKind::Inflow,
            Self::NoOtherOutflows { .. } => CheckKind::NoOtherOutflows,
            Self::InvokesOnly { .. } => CheckKind::InvokesOnly,
            Self::Delegates { .. } => CheckKind::Delegates,
            Self::NoDelegate { .. } => CheckKind::NoDelegate,
            Self::Closes { .. } => CheckKind::Closes,
        }
    }

    pub fn outflow(&self) -> Option<Movement<A, N>> {
        let Self::Outflow { from, mint, max } = *self else { return None };

        Some(Movement { owner: from, mint, amount: max })
    }

    pub fn inflow(&self) -> Option<Movement<A, N>> {
        let Self::Inflow { to, mint, min } = *self else { return None };

        Some(Movement { owner: to, mint, amount: min })
    }

    /// The sender of a `noOtherOutflows`.
    pub fn no_other_outflows(&self) -> Option<A> {
        let Self::NoOtherOutflows { from } = *self else { return None };

        Some(from)
    }

    pub fn invokes_only(&self) -> Option<Range<ImplementationAddresses>> {
        let Self::InvokesOnly { programs } = *self else { return None };

        Some(programs)
    }

    pub fn closes(&self) -> Option<Holding<A>> {
        let Self::Closes { from, mint } = *self else { return None };

        Some(Holding { owner: from, mint })
    }

    pub fn delegate_rule(&self) -> Option<DelegateRule<A, N>> {
        match *self {
            Self::Delegates { from, mint, to, max } => {
                Some(DelegateRule { holding: Holding { owner: from, mint }, delegate: Some(Allowance { to, max }) })
            }
            Self::NoDelegate { from, mint } => {
                Some(DelegateRule { holding: Holding { owner: from, mint }, delegate: None })
            }
            Self::Outflow { .. }
            | Self::Inflow { .. }
            | Self::NoOtherOutflows { .. }
            | Self::InvokesOnly { .. }
            | Self::Closes { .. } => None,
        }
    }

    /// The account that the check names as a sender or a receiver of value.
    #[cfg(not(target_os = "solana"))]
    pub fn sender_or_receiver(&self) -> Option<A> {
        match *self {
            Self::Outflow { from, .. } | Self::NoOtherOutflows { from } | Self::Closes { from, .. } => Some(from),
            Self::Inflow { to, .. } => Some(to),
            Self::InvokesOnly { .. } | Self::Delegates { .. } | Self::NoDelegate { .. } => None,
        }
    }

    /// Every address that the check names, in the order that it states them.
    pub fn addresses(&self) -> impl Iterator<Item = A> {
        let addresses = match *self {
            Self::Outflow { from, mint, .. } | Self::NoDelegate { from, mint } | Self::Closes { from, mint } => {
                [Some(from), Some(mint), None]
            }
            Self::Inflow { to, mint, .. } => [Some(to), Some(mint), None],
            Self::NoOtherOutflows { from } => [Some(from), None, None],
            Self::InvokesOnly { .. } => [None, None, None],
            Self::Delegates { from, mint, to, .. } => [Some(from), Some(mint), Some(to)],
        };

        addresses.into_iter().flatten()
    }

    /// An outflow's or a delegation's `max`, or an inflow's `min`.
    pub fn amount(&self) -> Option<N> {
        self.limit().or(self.inflow()).map(|movement| movement.amount)
    }

    /// What an outflow or a delegation lets leave a holding.
    pub fn limit(&self) -> Option<Movement<A, N>> {
        match *self {
            Self::Outflow { from, mint, max } | Self::Delegates { from, mint, max, .. } => {
                Some(Movement { owner: from, mint, amount: max })
            }
            Self::Inflow { .. }
            | Self::NoOtherOutflows { .. }
            | Self::InvokesOnly { .. }
            | Self::NoDelegate { .. }
            | Self::Closes { .. } => None,
        }
    }
}

/// The document that states a postcondition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stater {
    Interface,
    Implementation,
}

impl CheckKind {
    /// An interface names no programs, so it cannot state `InvokesOnly`.
    pub fn stated_by(self, stater: Stater) -> bool {
        match (self, stater) {
            (Self::InvokesOnly, Stater::Interface) => false,
            (Self::InvokesOnly, Stater::Implementation)
            | (
                Self::Outflow
                | Self::Inflow
                | Self::NoOtherOutflows
                | Self::Delegates
                | Self::NoDelegate
                | Self::Closes,
                Stater::Interface | Stater::Implementation,
            ) => true,
        }
    }
}

/// The rules that a postcondition of either document holds: each value names an entry of `counts`,
/// `stater` may state the check, and only the amount names a literal.
pub(crate) fn check_post_condition(
    counts: Counts,
    check: &Check<ValueRef, ValueRef>,
    stater: Stater,
) -> Result<(), SpecError> {
    if !check.kind().stated_by(stater) {
        return Err(SpecError::BadCode);
    }

    check.addresses().chain(check.amount()).try_for_each(|value| counts.check_value(value))?;

    if let Check::InvokesOnly { programs } = check {
        programs.within(counts.implementation_addresses)?;
    }

    if check.addresses().any(|value| value.is_literal()) {
        return Err(SpecError::BadCode);
    }

    Ok(())
}

/// A postcondition as it is stored. A new check is a new variant. A `Delegates` keeps its `to`
/// last, after the three values that the other checks also hold.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum PostCondition {
    Outflow { from: ValueRef, mint: ValueRef, max: ValueRef, zero: Zero2 } = 1,
    Inflow { to: ValueRef, mint: ValueRef, min: ValueRef, zero: Zero2 } = 2,
    NoOtherOutflows { from: ValueRef, zero: Zero6 } = 3,
    InvokesOnly { zero: Zero6, programs: Range<ImplementationAddresses> } = 4,
    Delegates { from: ValueRef, mint: ValueRef, max: ValueRef, to: ValueRef } = 5,
    NoDelegate { from: ValueRef, mint: ValueRef, zero: Zero4 } = 6,
    Closes { from: ValueRef, mint: ValueRef, zero: Zero4 } = 7,
}

const _: () = assert!(core::mem::size_of::<PostCondition>() == 9);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct PostConditionV1 {
    pub condition: Checked<PostCondition, 9>,
}

impl PostConditionV1 {
    pub fn new(check: Check<ValueRef, ValueRef>) -> Self {
        const Z2: Zero2 = Zero2(Zero::Zero, Zero::Zero);
        const Z4: Zero4 = Zero4(Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero);
        const Z6: Zero6 = Zero6(Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero, Zero::Zero);

        let condition = match check {
            Check::Outflow { from, mint, max } => PostCondition::Outflow { from, mint, max, zero: Z2 },
            Check::Inflow { to, mint, min } => PostCondition::Inflow { to, mint, min, zero: Z2 },
            Check::NoOtherOutflows { from } => PostCondition::NoOtherOutflows { from, zero: Z6 },
            Check::InvokesOnly { programs } => PostCondition::InvokesOnly { zero: Z6, programs },
            Check::Delegates { from, mint, to, max } => PostCondition::Delegates { from, mint, max, to },
            Check::NoDelegate { from, mint } => PostCondition::NoDelegate { from, mint, zero: Z4 },
            Check::Closes { from, mint } => PostCondition::Closes { from, mint, zero: Z4 },
        };

        Self { condition: Checked::new(condition) }
    }

    pub fn decode(&self) -> Result<Check<ValueRef, ValueRef>, SpecError> {
        Ok(match self.condition.get()? {
            PostCondition::Outflow { from, mint, max, .. } => Check::Outflow { from, mint, max },
            PostCondition::Inflow { to, mint, min, .. } => Check::Inflow { to, mint, min },
            PostCondition::NoOtherOutflows { from, .. } => Check::NoOtherOutflows { from },
            PostCondition::InvokesOnly { programs, .. } => Check::InvokesOnly { programs },
            PostCondition::Delegates { from, mint, max, to } => Check::Delegates { from, mint, to, max },
            PostCondition::NoDelegate { from, mint, .. } => Check::NoDelegate { from, mint },
            PostCondition::Closes { from, mint, .. } => Check::Closes { from, mint },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_pinned() {
        assert_eq!(core::mem::size_of::<PostConditionV1>(), 9);
    }

    #[test]
    fn only_an_amount_names_a_literal() {
        let literal = ValueRef::Literal(crate::Index::new(4));
        let input = ValueRef::Input(crate::Index::new(0));
        let counts = Counts {
            inputs: Some(1),
            implementation_inputs: 0,
            outputs: Some(0),
            accounts: 0,
            addresses: 0,
            literals: 5,
            implementation_addresses: 0,
            implementation_literals: 0,
            bumps: false,
        };
        let index = |check| check_post_condition(counts, &check, Stater::Interface);

        assert_eq!(index(Check::Outflow { from: input, mint: input, max: literal }), Ok(()));
        assert_eq!(index(Check::Outflow { from: input, mint: input, max: input }), Ok(()));
        assert_eq!(index(Check::Outflow { from: literal, mint: input, max: input }), Err(SpecError::BadCode));
        assert_eq!(index(Check::Closes { from: input, mint: literal }), Err(SpecError::BadCode));
    }

    #[test]
    fn each_check_round_trips_its_stored_bytes() {
        let value = |index| ValueRef::Input(crate::Index::new(index));
        let checks = [
            Check::Outflow { from: value(0), mint: value(1), max: value(2) },
            Check::Inflow { to: value(0), mint: value(1), min: value(2) },
            Check::NoOtherOutflows { from: value(0) },
            Check::InvokesOnly { programs: Range::new(1, 2) },
            Check::Delegates { from: value(0), mint: value(1), to: value(3), max: value(2) },
            Check::NoDelegate { from: value(0), mint: value(1) },
            Check::Closes { from: value(0), mint: value(1) },
        ];

        for check in checks {
            let stored = PostConditionV1::new(check);

            assert_eq!(stored.decode(), Ok(check));
            assert_eq!(bytemuck::bytes_of(&stored)[0], u8::from(check.kind()));
        }

        let delegates = PostConditionV1::new(checks[4]);
        assert_eq!(bytemuck::bytes_of(&delegates), [5, 1, 0, 1, 1, 1, 2, 1, 3]);
    }

    #[test]
    fn check_codes_are_pinned() {
        let codes = [
            CheckKind::Outflow,
            CheckKind::Inflow,
            CheckKind::NoOtherOutflows,
            CheckKind::InvokesOnly,
            CheckKind::Delegates,
            CheckKind::NoDelegate,
            CheckKind::Closes,
        ]
        .map(u8::from);

        assert_eq!(codes, [1, 2, 3, 4, 5, 6, 7]);
    }
}
