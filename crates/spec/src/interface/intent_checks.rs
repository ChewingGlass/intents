//! What a read's `intent` output must build (`DESIGN.md`, 4.20): a `bytes` output
//! of the same read that holds the SHA-256 of the instructions in message form, and an address output
//! that pays the intent's rent. A reader builds the stated intent with that payer and compares the
//! hash. No check reads the declaration, because a vote builds its witness again.

use bytemuck::{Pod, Zeroable};

#[cfg(not(target_os = "solana"))]
use super::view::Interface;
#[cfg(not(target_os = "solana"))]
use crate::{counts::check_index, BaseType, SpecError, ValueType};

/// Output `output` builds the instructions whose hash output `builds` holds, when output
/// `rent_payer` pays its rent. Each is an index into the interface's outputs.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct IntentCheckV1 {
    pub output: u8,
    pub builds: u8,
    pub rent_payer: u8,
}

const _: () = assert!(core::mem::size_of::<IntentCheckV1>() == 3);
const _: () = assert!(core::mem::offset_of!(IntentCheckV1, builds) == 1);
const _: () = assert!(core::mem::offset_of!(IntentCheckV1, rent_payer) == 2);
const _: () = assert!(core::mem::align_of::<IntentCheckV1>() == 1);

#[cfg(not(target_os = "solana"))]
impl<'a> Interface<'a> {
    pub fn intent_checks(&self) -> Result<&'a [IntentCheckV1], SpecError> {
        self.table(self.fixed().intent_checks)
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
