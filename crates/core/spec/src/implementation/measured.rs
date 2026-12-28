//! How an implementation measures each measured output of the interface after the transaction lands
//! (`DESIGN.md`, 4.1).

use crate::Entry;
use bytemuck::{CheckedBitPattern, NoUninit, Pod, Zeroable};

use super::view::Implementation;
use crate::values::counts::{check_index, Counts};
use crate::wire::{Checked, Index, MeasuredOutputs, Zero1};
use crate::{Place, SpecError, ValueRef};

/// How to measure the value of a measured output. A new measurement is a new variant.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, CheckedBitPattern, NoUninit)]
pub enum Measurement {
    /// How much a token balance grew, from the transaction's balances before and after.
    Increase { owner: ValueRef, mint: ValueRef, zero: Zero1 } = 1,
    /// How much a token balance shrank.
    Decrease { owner: ValueRef, mint: ValueRef, zero: Zero1 } = 2,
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
    /// Each measurement names a measured output of the interface, and reads values that
    /// `Place::Balance` allows. Each measured output has one measurement at most.
    pub(super) fn validate_measured_outputs(&self, counts: Counts, measured_outputs: usize) -> Result<(), SpecError> {
        let measurements = self.implementation_measured_outputs()?;
        measurements.iter().try_for_each(|measurement| {
            check_index(measurement.output, measured_outputs)?;
            check_measurement(counts, measurement)
        })?;

        match repeats_output(measurements) {
            true => Err(SpecError::BadRecipe),
            false => Ok(()),
        }
    }
}

fn check_measurement(counts: Counts, measurement: &MeasurementV1) -> Result<(), SpecError> {
    let (owner, mint) = match measurement.source()? {
        Measurement::Increase { owner, mint, .. } | Measurement::Decrease { owner, mint, .. } => (owner, mint),
    };

    [owner, mint].into_iter().try_for_each(|value| counts.check_at(Place::Balance, value))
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
        let sources = [Measurement::increase(owner, mint), Measurement::decrease(owner, mint)];

        sources
            .into_iter()
            .for_each(|source| assert_eq!(MeasurementV1::new(Index::new(3), source).source(), Ok(source)));
    }
}
