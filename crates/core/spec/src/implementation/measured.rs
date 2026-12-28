//! How an implementation measures each measured output of the interface (`DESIGN.md`, 4.1).

use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use super::view::Implementation;
use crate::values::counts::{check_index, Counts};
use crate::wire::{Accounts, Checked, ImplementationAddresses, Index, MeasuredOutputs, PodU16, Zero1};
use crate::{Place, RecipeKind, SpecError, ValueRef};

/// How to measure the value of a measured output. A new measurement is a new variant.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum Measurement {
    /// How much a token balance grew, from the transaction's balances before and after.
    Increase { owner: ValueRef, mint: ValueRef, zero: Zero1 } = 1,
    /// How much a token balance shrank.
    Decrease { owner: ValueRef, mint: ValueRef, zero: Zero1 } = 2,
    /// The unsigned integer at `offset` of account `account` after the step, which program `owner`
    /// owns. The type of the interface's measured output gives its width.
    Field { account: Index<Accounts>, owner: Index<ImplementationAddresses>, offset: PodU16, zero: Zero1 } = 3,
}

const _: () = assert!(core::mem::size_of::<Measurement>() == 6);

/// A measured output of the interface, and how to measure its value.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct MeasurementV1 {
    pub output: Index<MeasuredOutputs>,
    pub source: Checked<Measurement, 6>,
}

impl Measurement {
    pub const fn increase(owner: ValueRef, mint: ValueRef) -> Self {
        Self::Increase { owner, mint, zero: Zero1::ZERO }
    }

    pub const fn decrease(owner: ValueRef, mint: ValueRef) -> Self {
        Self::Decrease { owner, mint, zero: Zero1::ZERO }
    }

    pub const fn field(account: Index<Accounts>, owner: Index<ImplementationAddresses>, offset: u16) -> Self {
        Self::Field { account, owner, offset: PodU16::new(offset), zero: Zero1::ZERO }
    }
}

impl MeasurementV1 {
    pub fn new(output: Index<MeasuredOutputs>, source: Measurement) -> Self {
        Self { output, source: Checked::new(source) }
    }

    pub fn source(&self) -> Result<Measurement, SpecError> {
        self.source.get()
    }
}

impl Implementation<'_> {
    /// Each measurement names a measured output of the interface, and each measured output has one
    /// measurement at most.
    pub(super) fn validate_measured_outputs(&self, counts: Counts, measured_outputs: usize) -> Result<(), SpecError> {
        let rebuilt = matches!(self.recipe()?, RecipeKind::Static | RecipeKind::Program);
        let measurements = self.implementation_measured_outputs()?;
        measurements.iter().try_for_each(|measurement| {
            check_index(measurement.output, measured_outputs)?;
            check_measurement(counts, rebuilt, measurement.source()?)
        })?;

        match repeats_output(measurements) {
            true => Err(SpecError::BadRecipe),
            false => Ok(()),
        }
    }
}

/// A balance reads values that `Place::Balance` allows. A field holds what the step's instructions
/// write, so only a recipe whose instructions the registry builds again can measure one.
fn check_measurement(counts: Counts, rebuilt: bool, source: Measurement) -> Result<(), SpecError> {
    match source {
        Measurement::Increase { owner, mint, .. } | Measurement::Decrease { owner, mint, .. } => {
            [owner, mint].into_iter().try_for_each(|value| counts.check_at(Place::Balance, value))
        }
        Measurement::Field { .. } if !rebuilt => Err(SpecError::BadRecipe),
        Measurement::Field { account, owner, .. } => {
            check_index(account, counts.accounts)?;
            check_index(owner, counts.implementation_addresses)
        }
    }
}

/// Whether two measurements give the same measured output.
fn repeats_output(measurements: &[MeasurementV1]) -> bool {
    measurements.iter().enumerate().any(|(position, measurement)| {
        measurements.iter().take(position).any(|earlier| earlier.output == measurement.output)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn layouts_are_pinned() {
        assert_eq!(size_of::<MeasurementV1>(), 7);
    }

    #[test]
    fn a_measurement_decodes_back() {
        let owner = ValueRef::Input(Index::new(0));
        let mint = ValueRef::Output(Index::new(1));
        let sources = [
            Measurement::increase(owner, mint),
            Measurement::decrease(owner, mint),
            Measurement::field(Index::new(2), Index::new(1), 1208),
        ];

        sources
            .into_iter()
            .for_each(|source| assert_eq!(MeasurementV1::new(Index::new(3), source).source(), Ok(source)));
    }

    fn counts(accounts: usize, implementation_addresses: usize) -> Counts {
        Counts {
            inputs: 0,
            implementation_inputs: 0,
            outputs: 0,
            accounts,
            addresses: 0,
            literals: 0,
            implementation_addresses,
            implementation_literals: 0,
            bumps: false,
        }
    }

    #[test]
    fn a_field_names_an_account_and_an_owner_of_the_implementation() {
        let field = |account, owner| Measurement::field(Index::new(account), Index::new(owner), 8);

        assert_eq!(check_measurement(counts(3, 2), true, field(2, 1)), Ok(()));
        assert_eq!(check_measurement(counts(3, 2), true, field(3, 1)), Err(SpecError::BadIndex));
        assert_eq!(check_measurement(counts(3, 2), true, field(2, 2)), Err(SpecError::BadIndex));
    }

    #[test]
    fn a_field_needs_a_recipe_that_the_registry_builds_again() {
        let field = Measurement::field(Index::new(0), Index::new(0), 8);

        assert_eq!(check_measurement(counts(1, 1), false, field), Err(SpecError::BadRecipe));
    }
}
