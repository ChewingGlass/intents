use bytemuck::{Pod, Zeroable};

use crate::code::wire_code;
use crate::{PoolRefV1, RangeV1, ValueRefV1};

wire_code! {
    pub enum CheckKind {
        Outflow = 1,
        Inflow = 2,
        NoOtherOutflows = 3,
        NoAuthorityChange = 4,
        /// Only an implementation can state it, because an interface names no programs.
        InvokesOnly = 5,
        /// The owner's token accounts of a mint have the delegate, for at most an amount.
        Delegates = 6,
        /// The owner's token accounts of a mint have no delegate.
        NoDelegate = 7,
        /// `from` sends none of the mint: an outflow bounded at zero. `args` are `from` and `mint`.
        NoOutflow = 8,
        /// `from`'s token accounts of the mint close in the span. Each ends with no lamports, so it
        /// holds nothing, and its lamports go to `from`. `args` are `from` and `mint`.
        Closes = 9,
        /// Each authority of the account's kind that a signer input holds before the span names
        /// `to` after it. `args` are the account and `to`. Only an implementation can state it,
        /// because the account kinds are its own (spec 1.9).
        SetsAuthority = 10,
    }
}

/// `args` are `from`, `mint`, and `max` for an outflow, `to`, `mint`, and `min` for an inflow,
/// `from`, `mint`, and `max` for a delegation, the account and `to` for `SetsAuthority`, and the
/// account first for the other checks. An unused
/// argument has source `None`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct PostConditionV1 {
    pub check: u8,
    pub args: [ValueRefV1; 3],
    /// A range of the addresses table, for `InvokesOnly`. A `Delegates` holds its delegate here, as
    /// a `ValueRefV1` of the same two bytes, because it needs a fourth value.
    pub programs: RangeV1,
    /// A message template before spec 1.8, and empty from it.
    pub message: PoolRefV1,
}

impl PostConditionV1 {
    /// From spec 1.8 the renderer words each guarantee from its check, so a postcondition holds no
    /// message. An earlier document holds one, which no reader prints.
    pub fn check_message_absent(&self, spec_minor: u8) -> Result<(), crate::SpecError> {
        match spec_minor < crate::GUARANTEES_MINOR || self.message == PoolRefV1::default() {
            true => Ok(()),
            false => Err(crate::SpecError::BadText),
        }
    }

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
        assert_eq!(core::mem::size_of::<PostConditionV1>(), 13);
    }
}
