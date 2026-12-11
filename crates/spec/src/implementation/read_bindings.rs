//! The read implementation that serves each read of the interface (`DESIGN.md`, 4.21), such as
//! `token2022.create.quote` for the `quote` read of `token.create`. A client runs the bound
//! implementation, so two implementations of a read interface that `applies` cannot tell apart give
//! each action its own quote.
//!
//! Nobody signs a binding, and no check reads it. The postconditions bound every value that a read
//! fills.

use bytemuck::{Pod, Zeroable};

use super::flow::DocumentRefV1;
#[cfg(not(target_os = "solana"))]
use super::{view::Implementation, wire::RecipeKind};
#[cfg(not(target_os = "solana"))]
use crate::{counts::Counts, input_checks::check_read_inputs, refs::InputTable, wire::ReadInputV1, SpecError};
use crate::{PoolRefV1, RangeV1};

/// `read` names a read of the interface. `implementation` names the lowest version that it accepts,
/// as `implements` does.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ReadBindingV1 {
    pub read: PoolRefV1,
    pub implementation: DocumentRefV1,
    /// A range of the read inputs: the read implementation's own inputs that the binding binds.
    pub inputs: RangeV1,
}

const _: () = assert!(core::mem::size_of::<ReadBindingV1>() == 80);
const _: () = assert!(core::mem::offset_of!(ReadBindingV1, implementation) == 4);
const _: () = assert!(core::mem::offset_of!(ReadBindingV1, inputs) == 78);
const _: () = assert!(core::mem::align_of::<ReadBindingV1>() == 1);

#[cfg(not(target_os = "solana"))]
impl<'a> Implementation<'a> {
    pub fn read_bindings(&self) -> Result<&'a [ReadBindingV1], SpecError> {
        self.table(self.fixed().read_bindings)
    }

    /// The inputs that `binding` binds, each to an input of the interface or of this implementation,
    /// or to a literal.
    pub fn read_inputs(&self, binding: &ReadBindingV1) -> Result<&'a [ReadInputV1], SpecError> {
        let all: &[ReadInputV1] = self.table(self.fixed().read_inputs)?;

        all.get(binding.inputs.within(all.len())?).ok_or(SpecError::BadIndex)
    }

    /// The implementation bound to the read `name`, or none when the client picks it by `applies`.
    pub fn read_binding(&self, name: &[u8]) -> Result<Option<&'a ReadBindingV1>, SpecError> {
        Ok(self.read_bindings()?.iter().find(|binding| self.text(binding.read) == Ok(name)))
    }

    /// A read interface states no reads, so a read binds none. Each name and each implementation's
    /// name is an id part, a read is bound once, and each binding names an implementation.
    pub(super) fn validate_read_bindings(&self) -> Result<(), SpecError> {
        let bindings = self.read_bindings()?;
        let reads = matches!(self.recipe()?, RecipeKind::Read | RecipeKind::RemoteOutputs);

        if reads && !bindings.is_empty() {
            return Err(SpecError::BadRecipe);
        }

        bindings.iter().enumerate().try_for_each(|(position, binding)| {
            let read = self.text(binding.read)?;
            let repeated =
                bindings.iter().skip(position.saturating_add(1)).any(|other| self.text(other.read) == Ok(read));

            if repeated || binding.implementation.is_empty() {
                return Err(SpecError::BadIndex);
            }

            crate::name::check_id_part(read)?;
            crate::name::check_id_part(self.text(binding.implementation.name)?).map(|_| ())
        })
    }

    pub(super) fn validate_read_inputs(&self, counts: Counts) -> Result<(), SpecError> {
        let allowed = [InputTable::Interface, InputTable::Implementation];

        self.read_bindings()?
            .iter()
            .try_for_each(|binding| check_read_inputs(self, counts, self.read_inputs(binding)?, &allowed))
    }
}
