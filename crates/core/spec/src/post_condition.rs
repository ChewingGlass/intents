use bytemuck::{Pod, Zeroable};

use crate::code::wire_code;
use crate::counts::Counts;
use crate::layout::{Addresses, Range};
use crate::{SpecError, ValueRef, ValueRefV1, ValueSource};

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
        programs: Range<Addresses>,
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

/// An outflow's or an inflow's bound on what `owner` holds of `mint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Movement<A, N> {
    pub owner: A,
    pub mint: A,
    pub amount: N,
}

/// The token accounts of `owner` of `mint`.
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

    pub fn invokes_only(&self) -> Option<Range<Addresses>> {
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

    /// An outflow's or a delegation's `max`, or an inflow's `min`.
    pub fn amount(&self) -> Option<N> {
        match *self {
            Self::Outflow { max, .. } | Self::Delegates { max, .. } => Some(max),
            Self::Inflow { min, .. } => Some(min),
            Self::NoOtherOutflows { .. } | Self::InvokesOnly { .. } | Self::NoDelegate { .. } | Self::Closes { .. } => {
                None
            }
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
/// `stater` may state the check, only the amount names a literal, and only `InvokesOnly` and
/// `Delegates` use `programs`. It returns the literal that the amount names, which the document
/// then reads as an amount.
pub(crate) fn check_post_condition(
    counts: Counts,
    condition: &PostConditionV1,
    stater: Stater,
) -> Result<Option<u8>, SpecError> {
    condition.args.iter().try_for_each(|arg| counts.check_value(ValueRef::try_from(*arg)?))?;
    let check = condition.decode()?;

    if !check.kind().stated_by(stater) {
        return Err(SpecError::BadCode);
    }

    let literal = literal_amount_index(&check, condition)?;

    match check {
        Check::InvokesOnly { programs } => {
            programs.within(counts.addresses)?;
        }
        Check::Delegates { to, .. } => counts.check_value(to)?,
        Check::Outflow { .. }
        | Check::Inflow { .. }
        | Check::NoOtherOutflows { .. }
        | Check::NoDelegate { .. }
        | Check::Closes { .. } => {
            if condition.programs.count() != 0 {
                return Err(SpecError::BadCode);
            }
        }
    }

    Ok(literal)
}

/// The literal that the check's amount names, if it names one. Only the amount can be a literal.
fn literal_amount_index(
    check: &Check<ValueRef, ValueRef>,
    condition: &PostConditionV1,
) -> Result<Option<u8>, SpecError> {
    let literals = condition.args.iter().filter(|arg| arg.source == u8::from(ValueSource::Literal)).count();
    let amount = check.amount().filter(|amount| amount.source == ValueSource::Literal);

    match (literals, amount) {
        (0, _) => Ok(None),
        (1, Some(amount)) => Ok(Some(amount.index)),
        (_, _) => Err(SpecError::BadCode),
    }
}

/// `args` are `from`, `mint`, and `max` for an outflow, `to`, `mint`, and `min` for an inflow,
/// `from`, `mint`, and `max` for a delegation, and the account first for the other checks. An
/// unused argument has source `None`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct PostConditionV1 {
    pub check: u8,
    pub args: [ValueRefV1; 3],
    /// The programs of an `InvokesOnly`. A `Delegates` holds its delegate here, as
    /// a `ValueRefV1` of the same two bytes, because it needs a fourth value.
    pub programs: Range<Addresses>,
}

impl PostConditionV1 {
    /// The delegate of a `Delegates` check.
    pub fn delegate(&self) -> ValueRefV1 {
        ValueRefV1 { source: self.programs.first(), index: self.programs.count() }
    }

    /// The check with the values that it uses. It reads no unused argument.
    pub fn decode(&self) -> Result<Check<ValueRef, ValueRef>, SpecError> {
        let [first, second, third] = self.args.map(ValueRef::try_from);

        Ok(match CheckKind::try_from(self.check)? {
            CheckKind::Outflow => Check::Outflow { from: first?, mint: second?, max: third? },
            CheckKind::Inflow => Check::Inflow { to: first?, mint: second?, min: third? },
            CheckKind::NoOtherOutflows => Check::NoOtherOutflows { from: first? },
            CheckKind::InvokesOnly => Check::InvokesOnly { programs: self.programs },
            CheckKind::Delegates => {
                Check::Delegates { from: first?, mint: second?, to: ValueRef::try_from(self.delegate())?, max: third? }
            }
            CheckKind::NoDelegate => Check::NoDelegate { from: first?, mint: second? },
            CheckKind::Closes => Check::Closes { from: first?, mint: second? },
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
        let literal = ValueRefV1 { source: ValueSource::Literal.into(), index: 4 };
        let input = ValueRefV1 { source: ValueSource::Input.into(), index: 0 };
        let condition =
            |check: CheckKind, args| PostConditionV1 { check: check.into(), args, ..PostConditionV1::default() };
        let index = |condition: PostConditionV1| literal_amount_index(&condition.decode()?, &condition);

        assert_eq!(index(condition(CheckKind::Outflow, [input, input, literal])), Ok(Some(4)));
        assert_eq!(index(condition(CheckKind::Outflow, [input, input, input])), Ok(None));
        assert_eq!(index(condition(CheckKind::Outflow, [literal, input, input])), Err(SpecError::BadCode));
        assert_eq!(index(condition(CheckKind::Closes, [input, input, literal])), Err(SpecError::BadCode));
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
