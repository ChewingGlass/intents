//! Where each landed output of the interface gets its value after the transaction lands
//! (`DESIGN.md`, 4.1).

use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

#[cfg(not(target_os = "solana"))]
use super::view::Implementation;
use crate::wire::{Checked, Index, LandedOutputs, Zero, Zero1};
#[cfg(not(target_os = "solana"))]
use crate::Place;
use crate::{SpecError, ValueRef};

/// Where the value of a landed output comes from. A new source is a new variant.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum LandedSource {
    /// How much a token balance grew, from the transaction's balances before and after.
    Increase { owner: ValueRef, mint: ValueRef, zero: Zero1 } = 1,
    /// How much a token balance shrank.
    Decrease { owner: ValueRef, mint: ValueRef, zero: Zero1 } = 2,
}

const _: () = assert!(core::mem::size_of::<LandedSource>() == 6);

/// A landed output of the interface, and where its value comes from.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct LandedV1 {
    pub output: Index<LandedOutputs>,
    pub source: Checked<LandedSource, 6>,
}

impl LandedSource {
    pub const fn increase(owner: ValueRef, mint: ValueRef) -> Self {
        Self::Increase { owner, mint, zero: Zero1(Zero::Zero) }
    }

    pub const fn decrease(owner: ValueRef, mint: ValueRef) -> Self {
        Self::Decrease { owner, mint, zero: Zero1(Zero::Zero) }
    }
}

impl LandedV1 {
    pub fn new(output: Index<LandedOutputs>, source: LandedSource) -> Self {
        Self { output, source: Checked::new(source) }
    }

    pub fn source(&self) -> Result<LandedSource, SpecError> {
        self.source.get()
    }
}

#[cfg(not(target_os = "solana"))]
impl Implementation<'_> {
    /// Each balance names an owner and a mint, and each landed output has one binding at most.
    pub(super) fn validate_landed(&self) -> Result<(), SpecError> {
        let landed = self.landed()?;
        landed.iter().try_for_each(|binding| self.check_landed(binding))?;

        match repeats_output(landed) {
            true => Err(SpecError::BadRecipe),
            false => Ok(()),
        }
    }

    fn check_landed(&self, binding: &LandedV1) -> Result<(), SpecError> {
        match binding.source()? {
            LandedSource::Increase { owner, mint, .. } | LandedSource::Decrease { owner, mint, .. } => {
                [owner, mint].into_iter().try_for_each(|value| self.check_balance_value(value))
            }
        }
    }

    /// A value that `Place::Balance` allows. An address names an entry of the implementation's table.
    fn check_balance_value(&self, value: ValueRef) -> Result<(), SpecError> {
        if !Place::Balance.allows(value) {
            return Err(SpecError::BadIndex);
        }

        match value {
            ValueRef::ImplementationAddress(address) => self.entry(address).map(|_| ()),
            ValueRef::Address(_) => Err(SpecError::BadIndex),
            ValueRef::None(_)
            | ValueRef::Input(_)
            | ValueRef::Output(_)
            | ValueRef::Payer(_)
            | ValueRef::Account(_)
            | ValueRef::Literal(_)
            | ValueRef::ImplementationLiteral(_)
            | ValueRef::Bumps(_)
            | ValueRef::ImplementationInput(_)
            | ValueRef::NestedCall(_) => Ok(()),
        }
    }
}

/// Whether two bindings give the same landed output.
#[cfg(not(target_os = "solana"))]
fn repeats_output(bindings: &[LandedV1]) -> bool {
    bindings
        .iter()
        .enumerate()
        .any(|(position, binding)| bindings.iter().take(position).any(|earlier| earlier.output == binding.output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn layouts_are_pinned() {
        assert_eq!(size_of::<LandedV1>(), 7);
    }

    #[test]
    fn a_landed_source_decodes_back() {
        let owner = ValueRef::Input(Index::new(0));
        let mint = ValueRef::Output(Index::new(1));
        let sources = [LandedSource::increase(owner, mint), LandedSource::decrease(owner, mint)];

        sources.into_iter().for_each(|source| assert_eq!(LandedV1::new(Index::new(3), source).source(), Ok(source)));
    }
}
