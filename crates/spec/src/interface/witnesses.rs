//! Where a client takes the witness of an intent output from (`DESIGN.md`, 4.21): a read's `intent`
//! output. The intent check of that output names the output that pays the witness's rent. Nobody
//! signs them, and no check reads them, because `begin_intent` builds the witness and compares it
//! with the output.

use bytemuck::{Pod, Zeroable};

#[cfg(not(target_os = "solana"))]
use super::view::Interface;
use crate::PoolRefV1;
#[cfg(not(target_os = "solana"))]
use crate::{counts::check_index, BaseType, SpecError, ValueType};

/// The witness of output `output` is output `intent` of read `read`, by the name of one of the read
/// interface's outputs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct WitnessSourceV1 {
    pub output: u8,
    pub read: u8,
    pub intent: PoolRefV1,
}

const _: () = assert!(core::mem::size_of::<WitnessSourceV1>() == 6);
const _: () = assert!(core::mem::offset_of!(WitnessSourceV1, intent) == 2);
const _: () = assert!(core::mem::align_of::<WitnessSourceV1>() == 1);

#[cfg(not(target_os = "solana"))]
impl<'a> Interface<'a> {
    pub fn witness_sources(&self) -> Result<&'a [WitnessSourceV1], SpecError> {
        self.table(self.fixed().witness_sources)
    }

    /// The source of the witness of output `output`, or `None` when the caller states it.
    pub fn witness_source(&self, output: u8) -> Result<Option<&'a WitnessSourceV1>, SpecError> {
        Ok(self.witness_sources()?.iter().find(|source| source.output == output))
    }

    /// Each source names an intent output once, and a read of this interface by index. The name is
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
            let name = self.text(source.intent)?;

            let fits = !repeated
                && output.value_type()? == ValueType { base: BaseType::Intent, array: false }
                && crate::is_id_part(name);

            match fits {
                true => Ok(()),
                false => Err(SpecError::BadIndex),
            }
        })
    }
}
