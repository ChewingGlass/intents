//! What a read's `intent` output must build (`DESIGN.md`, 4.20). Spec 1.11 adds it: a `bytes` output
//! of the same read that holds the SHA-256 of the instructions in message form, and an address output
//! that pays the intent's rent. A reader builds the stated intent with that payer and compares the
//! hash. No check reads the declaration, because a vote builds its witness again.

use bytemuck::{Pod, Zeroable};

use super::keywords::InterfaceKeywordsV1;
use super::sources::InterfaceSourcesV1;
use super::view::Interface;
use super::wire::{InterfaceExtensionV1, InterfaceLandedV1, InterfaceSuggestionsV1};
use super::witnesses::InterfaceWitnessesV1;
use crate::counts::check_index;
use crate::region::Region;
use crate::{BaseType, SpecError, TableRefV1, ValueType, CHECKS_MINOR};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct InterfaceIntentChecksV1 {
    pub intent_checks: TableRefV1,
}

/// Output `output` builds the instructions whose hash output `builds` holds, when output
/// `rent_payer` pays its rent. Each is an index into the interface's outputs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct IntentCheckV1 {
    pub output: u8,
    pub builds: u8,
    pub rent_payer: u8,
}

const _: () = assert!(core::mem::size_of::<InterfaceIntentChecksV1>() == 3);
const _: () = assert!(core::mem::size_of::<IntentCheckV1>() == 3);
const _: () = assert!(core::mem::offset_of!(IntentCheckV1, builds) == 1);
const _: () = assert!(core::mem::offset_of!(IntentCheckV1, rent_payer) == 2);
const _: () = assert!(core::mem::align_of::<IntentCheckV1>() == 1);

impl<'a> Interface<'a> {
    /// The intent checks' fixed part, after the witness sources (spec 1.11).
    fn intent_checks_part(&self) -> Result<Option<&'a InterfaceIntentChecksV1>, SpecError> {
        if self.fixed().header.spec_minor < CHECKS_MINOR {
            return Ok(None);
        }

        let offset = [
            core::mem::size_of::<InterfaceExtensionV1>(),
            core::mem::size_of::<InterfaceLandedV1>(),
            core::mem::size_of::<InterfaceSuggestionsV1>(),
            core::mem::size_of::<InterfaceSourcesV1>(),
            core::mem::size_of::<InterfaceKeywordsV1>(),
            core::mem::size_of::<InterfaceWitnessesV1>(),
        ]
        .into_iter()
        .fold(0usize, usize::saturating_add);

        Region::new(self.extension()).fixed(offset).map(Some)
    }

    pub fn intent_checks(&self) -> Result<&'a [IntentCheckV1], SpecError> {
        match self.intent_checks_part()? {
            Some(part) => self.table(part.intent_checks),
            None => Ok(&[]),
        }
    }

    /// The check of output `output`, or `None` when the interface states none.
    pub fn intent_check(&self, output: u8) -> Result<Option<&'a IntentCheckV1>, SpecError> {
        Ok(self.intent_checks()?.iter().find(|check| check.output == output))
    }

    /// Only a read states checks. Each names a stated intent output once, a `bytes` output, and an
    /// address output.
    pub(super) fn check_intent_checks(&self) -> Result<(), SpecError> {
        let checks = self.intent_checks()?;
        let outputs = self.outputs()?;
        let type_of = |index: u8| {
            check_index(index, outputs.len())?;
            outputs.get(usize::from(index)).ok_or(SpecError::BadIndex)?.value_type()
        };
        let scalar = |base| ValueType { base, array: false };

        if !checks.is_empty() && !self.is_read() {
            return Err(SpecError::BadCode);
        }

        checks.iter().enumerate().try_for_each(|(position, check)| {
            let repeated = checks.iter().skip(position.saturating_add(1)).any(|other| other.output == check.output);
            let fits = !repeated
                && type_of(check.output)? == scalar(BaseType::StatedIntent)
                && type_of(check.builds)? == scalar(BaseType::Bytes)
                && type_of(check.rent_payer)? == scalar(BaseType::Address);

            match fits {
                true => Ok(()),
                false => Err(SpecError::BadIndex),
            }
        })
    }
}
