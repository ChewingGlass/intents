//! A flow step's intent, derived from the flow (`DESIGN.md`, 4.19). When the flow binds every input
//! of a step to an input of its own intent, a literal, or nothing, the step's intent follows from
//! the flow intent and the step's exact versions. A stated flow then carries 12 bytes for the step
//! in place of the whole intent. The bytes are the ones that `intents-compiler` writes for the
//! same intent.

use bytemuck::bytes_of;

use super::flow::StepValue;
use super::view::Implementation;
use crate::layout::Builder;
use crate::limits::INTENT_INPUTS;
use crate::wire::{DocumentIdV1, IntentDoc, SemverV1};
use crate::{Intent, SpecError, Text, ValueRef};

const FIXED_LEN: usize = core::mem::size_of::<IntentDoc>();
const POOL_REF_LEN: usize = core::mem::size_of::<Text>();

/// The exact versions of a step's interface and implementation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepVersions {
    pub interface: SemverV1,
    pub implementation: SemverV1,
}

impl StepVersions {
    pub const LEN: usize = 12;

    pub fn to_bytes(self) -> [u8; Self::LEN] {
        let mut bytes = [0; Self::LEN];
        let (interface, implementation) = bytes.split_at_mut(6);
        interface.copy_from_slice(bytes_of(&self.interface));
        implementation.copy_from_slice(bytes_of(&self.implementation));

        bytes
    }

    pub fn from_bytes(bytes: &[u8; Self::LEN]) -> Self {
        let (interface, implementation) = bytes.split_at(6);

        Self {
            interface: bytemuck::pod_read_unaligned(interface),
            implementation: bytemuck::pod_read_unaligned(implementation),
        }
    }
}

/// The intent of the flow's step at `binding.step` at `versions`. It holds the flow's options, and
/// each input that the flow binds. A payer, an earlier step's output, or any other value that only
/// a plan knows does not derive, so such a step carries its whole intent.
pub struct DerivedStepIntent<'a> {
    pub flow: Implementation<'a>,
    pub flow_intent: Intent<'a>,
    /// The step's position, from zero.
    pub step: u8,
    pub versions: StepVersions,
}

impl DerivedStepIntent<'_> {
    /// The length of the intent's bytes.
    pub fn byte_len(&self) -> Result<usize, SpecError> {
        let (count, pool) = self.inputs().try_fold((0usize, 0usize), |(count, pool), input| {
            Ok::<_, SpecError>((count.saturating_add(1), pool.saturating_add(input?.len())))
        })?;

        Ok(FIXED_LEN.saturating_add(count.saturating_mul(POOL_REF_LEN)).saturating_add(pool))
    }

    /// Writes the intent into `out`, which must hold exactly [`Self::byte_len`] bytes. The pool
    /// goes in place first, and then the generated writer writes the fixed part and the table.
    pub fn write(&self, out: &mut [u8]) -> Result<(), SpecError> {
        let count = self.flow.inputs_of_step(self.step, false)?.len();
        let mut texts = [Text::default(); INTENT_INPUTS];
        let texts = texts.get_mut(..count).ok_or(SpecError::TooLarge)?;
        let pool_start = FIXED_LEN.checked_add(core::mem::size_of_val(texts)).ok_or(SpecError::OutOfBounds)?;
        let (head, pool) = out.split_at_mut_checked(pool_start).ok_or(SpecError::Truncated)?;

        let pool_len = self.inputs().zip(texts.iter_mut()).try_fold(0usize, |at, (input, text)| {
            let input = input?;
            let end = at.checked_add(input.len()).ok_or(SpecError::OutOfBounds)?;
            pool.get_mut(at..end).ok_or(SpecError::Truncated)?.copy_from_slice(input);
            *text = Text::new(narrow(at)?, narrow(input.len())?);

            Ok::<_, SpecError>(end)
        })?;

        if pool_len != pool.len() {
            return Err(SpecError::LengthMismatch);
        }

        let named = self.flow.step(self.step)?;
        let pinned = |id: &DocumentIdV1, version: SemverV1| DocumentIdV1 { version, ..*id };
        let builder = Builder::<IntentDoc> {
            interface: pinned(&named.interface.id, self.versions.interface),
            implementation: pinned(&named.implementation.id, self.versions.implementation),
            flags: self.flow_intent.options()?.to_flags(),
            intent_inputs: texts,
            pool,
        };

        builder.write_head(head).map_err(|_| SpecError::OutOfBounds)
    }

    /// The value of each step input, in the step's order.
    fn inputs(&self) -> impl Iterator<Item = Result<&[u8], SpecError>> + '_ {
        let inputs = self.flow.inputs_of_step(self.step, false);

        let (inputs, failed) = match inputs {
            Ok(inputs) => (inputs, None),
            Err(error) => (&[][..], Some(Err(error))),
        };

        failed.into_iter().chain(inputs.iter().map(move |input| self.bound(input.value.get()?)))
    }

    /// A payer, or any value that only a plan knows, does not derive.
    fn bound(&self, value: ValueRef) -> Result<&[u8], SpecError> {
        let value = StepValue::try_from(value).map_err(|_| SpecError::BadRecipe)?;

        self.flow.step_value_bytes(&self.flow_intent, value)?.ok_or(SpecError::BadRecipe)
    }
}

fn narrow(value: usize) -> Result<u16, SpecError> {
    u16::try_from(value).map_err(|_| SpecError::OutOfBounds)
}
