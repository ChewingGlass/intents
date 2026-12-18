//! The data of the registry's `check_render_v1` and `check_direct_v1`, which a verifier calls with
//! the text that the owner signed. Neither check writes an account. Every account is a remaining
//! account, readonly, in the caller's order.

use alloc::vec::Vec;

use super::seeds::{CHECK_DIRECT_V1, CHECK_RENDER_V1};
use crate::wire::code::wire_code;
use crate::{Address, SpecError};

wire_code! {
    /// Whether the bundle that `check_render_v1` renders has steps. Anchor writes the variant index.
    pub enum BundleForm {
        /// One or more steps.
        Steps = 0,
        /// No step: the call pays only the relay fee.
        FeeOnly = 1,
    }
}

/// `CheckRenderArgs` with its discriminator. `calls` is `IndexedInstructions` over the remaining
/// accounts, and `text` is the registry part of the signed text.
pub fn check_render_data(
    principal: &Address,
    form: BundleForm,
    calls: &[u8],
    text: &[u8],
) -> Result<Vec<u8>, SpecError> {
    let mut data = [&CHECK_RENDER_V1[..], &principal.0, &[form.code()]].concat();
    write_vec(&mut data, calls)?;
    write_vec(&mut data, text)?;

    Ok(data)
}

/// `CheckDirectArgs` with its discriminator. `direct` is the borsh `DirectArgs`, which ends the data,
/// so a caller appends the bytes that it received without decoding them.
pub fn check_direct_data(
    principal: &Address,
    authority: &Address,
    calls: &[u8],
    text: &[u8],
    direct: &[u8],
) -> Result<Vec<u8>, SpecError> {
    let mut data = [&CHECK_DIRECT_V1[..], &principal.0, &authority.0].concat();
    write_vec(&mut data, calls)?;
    write_vec(&mut data, text)?;
    data.extend_from_slice(direct);

    Ok(data)
}

fn write_vec(data: &mut Vec<u8>, bytes: &[u8]) -> Result<(), SpecError> {
    let len = u32::try_from(bytes.len()).map_err(|_| SpecError::OutOfBounds)?;
    data.extend_from_slice(&len.to_le_bytes());
    data.extend_from_slice(bytes);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_check_writes_its_fields_in_order() {
        let render = check_render_data(&Address([1; 32]), BundleForm::FeeOnly, &[2], &[3, 4]).unwrap();
        let expected = [&CHECK_RENDER_V1[..], &[1; 32], &[1], &[1, 0, 0, 0, 2], &[2, 0, 0, 0, 3, 4]].concat();
        assert_eq!(render, expected);

        let direct = check_direct_data(&Address([1; 32]), &Address([5; 32]), &[], &[6], &[7, 8]).unwrap();
        let expected = [&CHECK_DIRECT_V1[..], &[1; 32], &[5; 32], &[0, 0, 0, 0], &[1, 0, 0, 0, 6], &[7, 8]].concat();
        assert_eq!(direct, expected);
    }

    #[test]
    fn each_bundle_form_keeps_its_code() {
        assert_eq!([BundleForm::Steps.code(), BundleForm::FeeOnly.code()], [0, 1]);
    }
}
