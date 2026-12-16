//! The read implementation that serves each read of the interface (`DESIGN.md`, 4.21), such as
//! `token2022.create.quote` for the `quote` read of `token.create`. A client runs the bound
//! implementation, so two implementations of a read interface that `applies` cannot tell apart give
//! each action its own quote.
//!
//! Nobody signs a binding, and no check reads it. The postconditions bound every value that a read
//! fills.

use crate::Entry;
use bytemuck::{Pod, Zeroable};

use super::document_ref::DocumentRefV1;
#[cfg(not(target_os = "solana"))]
use super::{entries::RecipeKind, view::Implementation};
use crate::wire::{ImplementationReadInputs, Range};
use crate::Text;
#[cfg(not(target_os = "solana"))]
use crate::{
    values::counts::Counts, values::input_checks::check_read_inputs, values::refs::InputTable,
    wire::repeat::repeated_after, SpecError,
};

/// `read` names a read of the interface. `implementation` names the lowest version that it accepts,
/// as `implements` does.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable, Entry)]
pub struct ReadBindingV1 {
    pub read: Text,
    pub implementation: DocumentRefV1,
    /// The read implementation's own inputs that the binding binds.
    pub inputs: Range<ImplementationReadInputs>,
}

const _: () = assert!(core::mem::size_of::<ReadBindingV1>() == 80);
const _: () = assert!(core::mem::offset_of!(ReadBindingV1, implementation) == 4);
const _: () = assert!(core::mem::offset_of!(ReadBindingV1, inputs) == 78);
const _: () = assert!(core::mem::align_of::<ReadBindingV1>() == 1);

#[cfg(not(target_os = "solana"))]
impl<'a> Implementation<'a> {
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
            let repeated = repeated_after(bindings, position, |binding| self.text(binding.read));

            if repeated || binding.implementation.is_empty() {
                return Err(SpecError::BadIndex);
            }

            crate::wire::name::check_id_part(read)?;
            crate::wire::name::check_id_part(self.text(binding.implementation.name)?).map(|_| ())
        })
    }

    pub(super) fn validate_read_inputs(&self, counts: Counts) -> Result<(), SpecError> {
        let allowed = [InputTable::Interface, InputTable::Implementation];

        self.read_bindings()?
            .iter()
            .try_for_each(|binding| check_read_inputs(self, counts, self.read_inputs(binding)?, &allowed))
    }
}
