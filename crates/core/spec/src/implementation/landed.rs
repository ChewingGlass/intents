//! Where each landed output of the interface gets its value after the transaction lands
//! (`DESIGN.md`, 4.1).

use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use super::view::Implementation;
use crate::values::counts::{check_index, Counts};
use crate::wire::{Checked, Index, LandedOutputs, Zero, Zero1};
use crate::{Interface, Place, SpecError, ValueRef};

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

impl Implementation<'_> {
    /// Each binding reads values that `Place::Balance` allows, and each landed output has one
    /// binding at most.
    pub(super) fn validate_landed(&self, counts: Counts) -> Result<(), SpecError> {
        let landed = self.landed()?;
        landed.iter().try_for_each(|binding| check_binding(counts, binding))?;

        match repeats_output(landed) {
            true => Err(SpecError::BadRecipe),
            false => Ok(()),
        }
    }

    /// Each binding names a landed output, an input and an output that `interface` has.
    pub fn check_landed(&self, interface: &Interface<'_>) -> Result<(), SpecError> {
        let outputs = interface.landed_outputs()?.len();
        let counts = Counts {
            inputs: Some(interface.inputs()?.len()),
            outputs: Some(interface.outputs()?.len()),
            ..self.counts()?
        };

        self.landed()?.iter().try_for_each(|binding| {
            check_index(binding.output, outputs)?;
            check_binding(counts, binding)
        })
    }
}

fn check_binding(counts: Counts, binding: &LandedV1) -> Result<(), SpecError> {
    let (owner, mint) = match binding.source()? {
        LandedSource::Increase { owner, mint, .. } | LandedSource::Decrease { owner, mint, .. } => (owner, mint),
    };

    [owner, mint].into_iter().try_for_each(|value| match Place::Balance.allows(value) {
        true => counts.check_value(value),
        false => Err(SpecError::BadIndex),
    })
}

/// Whether two bindings give the same landed output.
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
