//! The read implementation that serves each read of the interface (`DESIGN.md`, 4.21), such as
//! `token2022.create.quote` for the `quote` read of `token.create`. A client runs the bound
//! implementation, so two implementations of a read interface that `applies` cannot tell apart give
//! each action its own quote. Spec 1.7 adds them. Their fixed part follows the computed outputs'
//! fixed part in the extension area.
//!
//! Nobody signs a binding, and no check reads it. The postconditions bound every value that a read
//! fills.

use bytemuck::{Pod, Zeroable};

use super::build::BuildDocV1;
use super::compute::ComputeDocV1;
use super::flow::DocumentRefV1;
use super::landed::LandedDocV1;
use super::names::NamesDocV1;
use super::view::Implementation;
use super::wire::RecipeKind;
use crate::region::Region;
use crate::{PoolRefV1, SpecError, TableRefV1, READ_BINDINGS_MINOR};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ReadBindingsDocV1 {
    pub bindings: TableRefV1,
}

/// `read` names a read of the interface. `implementation` names the lowest version that it accepts,
/// as `implements` does.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ReadBindingV1 {
    pub read: PoolRefV1,
    pub implementation: DocumentRefV1,
}

const _: () = assert!(core::mem::size_of::<ReadBindingsDocV1>() == 3);
const _: () = assert!(core::mem::size_of::<ReadBindingV1>() == 78);
const _: () = assert!(core::mem::offset_of!(ReadBindingV1, implementation) == 4);
const _: () = assert!(core::mem::align_of::<ReadBindingV1>() == 1);

impl<'a> Implementation<'a> {
    /// The read bindings' fixed part, or none before spec 1.7.
    pub fn read_bindings_doc(&self) -> Result<Option<&'a ReadBindingsDocV1>, SpecError> {
        if self.spec_minor() < READ_BINDINGS_MINOR {
            return Ok(None);
        }

        let offset = self
            .recipe_extension_len()?
            .saturating_add(core::mem::size_of::<NamesDocV1>())
            .saturating_add(core::mem::size_of::<LandedDocV1>())
            .saturating_add(core::mem::size_of::<BuildDocV1>())
            .saturating_add(core::mem::size_of::<ComputeDocV1>());

        Region::new(self.extension()).fixed(offset).map(Some)
    }

    pub fn read_bindings(&self) -> Result<&'a [ReadBindingV1], SpecError> {
        match self.read_bindings_doc()? {
            Some(doc) => self.table(doc.bindings),
            None => Ok(&[]),
        }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixed_part_is_one_table() {
        assert_eq!(core::mem::size_of::<ReadBindingsDocV1>(), core::mem::size_of::<TableRefV1>());
    }
}
