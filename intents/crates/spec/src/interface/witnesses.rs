//! Where a client takes the witness of an intent output from (`DESIGN.md`, 4.21): a read's `intent`
//! output, and a read's address output that pays the witness's rent. Spec 1.10 adds them. Their fixed
//! part follows the keywords' fixed part in the extension area. Nobody signs them, and no check reads
//! them, because `verify_intent` builds the witness and compares it with the output.

use bytemuck::{Pod, Zeroable};

use super::keywords::InterfaceKeywordsV1;
use super::sources::InterfaceSourcesV1;
use super::view::Interface;
use super::wire::{InterfaceExtensionV1, InterfaceLandedV1, InterfaceSuggestionsV1};
use crate::counts::check_index;
use crate::region::Region;
use crate::{BaseType, PoolRefV1, SpecError, TableRefV1, ValueType, NESTED_MINOR};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InterfaceWitnessesV1 {
    pub witness_sources: TableRefV1,
}

/// The witness of output `output` is output `intent` of read `read`, and output `rent_payer` of the
/// same read pays its rent. Both names are of the read interface's outputs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct WitnessSourceV1 {
    pub output: u8,
    pub read: u8,
    pub intent: PoolRefV1,
    pub rent_payer: PoolRefV1,
}

const _: () = assert!(core::mem::size_of::<InterfaceWitnessesV1>() == 3);
const _: () = assert!(core::mem::size_of::<WitnessSourceV1>() == 10);
const _: () = assert!(core::mem::offset_of!(WitnessSourceV1, intent) == 2);
const _: () = assert!(core::mem::offset_of!(WitnessSourceV1, rent_payer) == 6);
const _: () = assert!(core::mem::align_of::<WitnessSourceV1>() == 1);

impl<'a> Interface<'a> {
    /// The witness sources' fixed part, after the keywords (spec 1.10).
    fn witnesses(&self) -> Result<Option<&'a InterfaceWitnessesV1>, SpecError> {
        if self.fixed().header.spec_minor < NESTED_MINOR {
            return Ok(None);
        }

        let offset = [
            core::mem::size_of::<InterfaceExtensionV1>(),
            core::mem::size_of::<InterfaceLandedV1>(),
            core::mem::size_of::<InterfaceSuggestionsV1>(),
            core::mem::size_of::<InterfaceSourcesV1>(),
            core::mem::size_of::<InterfaceKeywordsV1>(),
        ]
        .into_iter()
        .fold(0usize, usize::saturating_add);

        Region::new(self.extension()).fixed(offset).map(Some)
    }

    pub fn witness_sources(&self) -> Result<&'a [WitnessSourceV1], SpecError> {
        match self.witnesses()? {
            Some(witnesses) => self.table(witnesses.witness_sources),
            None => Ok(&[]),
        }
    }

    /// The source of the witness of output `output`, or `None` when the caller states it.
    pub fn witness_source(&self, output: u8) -> Result<Option<&'a WitnessSourceV1>, SpecError> {
        Ok(self.witness_sources()?.iter().find(|source| source.output == output))
    }

    /// Each source names an intent output once, and a read of this interface by index. Each name is
    /// a name, and the compiler checks the read interface's outputs in its catalog.
    pub(super) fn check_witness_sources(&self) -> Result<(), SpecError> {
        let sources = self.witness_sources()?;
        let outputs = self.outputs()?;
        let reads = self.reads()?.len();

        sources.iter().enumerate().try_for_each(|(position, source)| {
            let repeated = sources.iter().skip(position.saturating_add(1)).any(|other| other.output == source.output);
            check_index(source.output, outputs.len())?;
            check_index(source.read, reads)?;
            let output = outputs.get(usize::from(source.output)).ok_or(SpecError::BadIndex)?;
            let names = [self.text(source.intent)?, self.text(source.rent_payer)?];

            let fits = !repeated
                && output.value_type()? == ValueType { base: BaseType::Intent, array: false }
                && names.iter().all(|name| crate::is_id_part(name));

            match fits {
                true => Ok(()),
                false => Err(SpecError::BadIndex),
            }
        })
    }
}
