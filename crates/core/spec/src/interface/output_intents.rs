//! Where a client takes the call of an intent output from (`DESIGN.md`, 4.21): a `bytes` output of a
//! read, which holds the instruction data of the stored `execute`. Nobody signs it, and no check
//! reads it, because the registry compares the call with the output.

use crate::Entry;
use bytemuck::{Pod, Zeroable};

#[cfg(not(target_os = "solana"))]
use super::view::Interface;
use crate::wire::{Index, Outputs, Reads};
use crate::Text;
#[cfg(not(target_os = "solana"))]
use crate::{wire::repeat::repeated_after, BaseType, SpecError, ValueType};

/// The call of output `output` is output `intent` of read `read`, by the name of one of the read
/// interface's outputs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct OutputIntentSourceV1 {
    pub output: Index<Outputs>,
    pub read: Index<Reads>,
    pub intent: Text,
}

const _: () = assert!(core::mem::size_of::<OutputIntentSourceV1>() == 6);
const _: () = assert!(core::mem::offset_of!(OutputIntentSourceV1, intent) == 2);
const _: () = assert!(core::mem::align_of::<OutputIntentSourceV1>() == 1);

#[cfg(not(target_os = "solana"))]
impl<'a> Interface<'a> {
    /// The source of the call of intent output `output`, or `None` when the caller states it.
    pub fn output_intent_source(&self, output: Index<Outputs>) -> Result<Option<&'a OutputIntentSourceV1>, SpecError> {
        Ok(self.output_intent_sources()?.iter().find(|source| source.output == output))
    }

    /// Each source names an intent output once, and a read of this interface by index. The name is
    /// a name, and the compiler checks the read interface's outputs in its catalog.
    pub(super) fn check_output_intent_sources(&self) -> Result<(), SpecError> {
        let sources = self.output_intent_sources()?;

        sources.iter().enumerate().try_for_each(|(position, source)| {
            let repeated = repeated_after(sources, position, |source| source.output);
            let output = self.entry(source.output)?;
            self.entry(source.read)?;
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
