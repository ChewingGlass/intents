use bytemuck::{Pod, Zeroable};

use crate::code::wire_code;
use crate::{RangeV1, SpecError, ValueRefV1, ValueSource};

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

impl CheckKind {
    /// The position in `args` of the check's amount: an outflow's or a delegation's `max`, or an
    /// inflow's `min`.
    pub fn amount_arg(self) -> Option<usize> {
        match self {
            Self::Outflow | Self::Inflow | Self::Delegates => Some(2),
            Self::NoOtherOutflows | Self::InvokesOnly | Self::NoDelegate | Self::Closes => None,
        }
    }
}

/// The literal that the check's amount names, if it names one. Only the amount can be a literal.
pub(crate) fn literal_amount_index(kind: CheckKind, condition: &PostConditionV1) -> Result<Option<u8>, SpecError> {
    let mut literals =
        condition.args.iter().enumerate().filter(|(_, arg)| arg.source == u8::from(ValueSource::Literal));

    match (literals.next(), literals.next()) {
        (None, _) => Ok(None),
        (Some((position, arg)), None) if kind.amount_arg() == Some(position) => Ok(Some(arg.index)),
        (Some(_), _) => Err(SpecError::BadCode),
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
    /// A range of the addresses table, for `InvokesOnly`. A `Delegates` holds its delegate here, as
    /// a `ValueRefV1` of the same two bytes, because it needs a fourth value.
    pub programs: RangeV1,
}

impl PostConditionV1 {
    /// The delegate of a `Delegates` check.
    pub fn delegate(&self) -> ValueRefV1 {
        ValueRefV1 { source: self.programs.first, index: self.programs.count }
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
        let condition = |args| PostConditionV1 { check: CheckKind::Outflow.into(), args, ..PostConditionV1::default() };

        assert_eq!(literal_amount_index(CheckKind::Outflow, &condition([input, input, literal])), Ok(Some(4)));
        assert_eq!(literal_amount_index(CheckKind::Outflow, &condition([input, input, input])), Ok(None));
        assert_eq!(
            literal_amount_index(CheckKind::Outflow, &condition([literal, input, input])),
            Err(SpecError::BadCode)
        );
        assert_eq!(
            literal_amount_index(CheckKind::Closes, &condition([input, input, literal])),
            Err(SpecError::BadCode)
        );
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
