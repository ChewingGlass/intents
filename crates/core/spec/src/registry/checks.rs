//! The data of the registry's `check_render_v1` and `check_direct_v1`, which a verifier calls to get
//! the text that the owner must have signed. Each check returns the text as its return data, and
//! writes no account. Every account is a remaining account, readonly, in the caller's order.

use alloc::vec::Vec;

use super::seeds::{CHECK_DIRECT_V1, CHECK_RENDER_V1};
use crate::invocation::write_vec;
use crate::wire::code::wire_code;
use crate::{Address, SpecError};

/// The longest text that a registry check returns: the 1,024 bytes of return data. The verifier adds
/// the network and nonce lines, at most 70 bytes, so the signed text stays under the 1,212 bytes
/// that a Ledger signs. A text's length depends on the values that it prints and the intents that it
/// nests, so `prepare` checks each text, and the registry refuses a longer one.
pub const MAX_CHECKED_TEXT_LEN: usize = 1_024;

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
/// accounts.
pub fn check_render_data(principal: &Address, form: BundleForm, calls: &[u8]) -> Result<Vec<u8>, SpecError> {
    let mut data = [&CHECK_RENDER_V1[..], &principal.0, &[form.code()]].concat();
    write_vec(&mut data, calls)?;

    Ok(data)
}

/// `CheckDirectArgs` with its discriminator. `direct` is the borsh `DirectArgs`, which ends the data,
/// so a caller appends the bytes that it received without decoding them.
pub fn check_direct_data(
    principal: &Address,
    authority: &Address,
    calls: &[u8],
    direct: &[u8],
) -> Result<Vec<u8>, SpecError> {
    let mut data = [&CHECK_DIRECT_V1[..], &principal.0, &authority.0].concat();
    write_vec(&mut data, calls)?;
    data.extend_from_slice(direct);

    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_check_writes_its_fields_in_order() {
        let render = check_render_data(&Address([1; 32]), BundleForm::FeeOnly, &[2]).unwrap();
        let expected = [&CHECK_RENDER_V1[..], &[1; 32], &[1], &[1, 0, 0, 0, 2]].concat();
        assert_eq!(render, expected);

        let direct = check_direct_data(&Address([1; 32]), &Address([5; 32]), &[], &[7, 8]).unwrap();
        let expected = [&CHECK_DIRECT_V1[..], &[1; 32], &[5; 32], &[0, 0, 0, 0], &[7, 8]].concat();
        assert_eq!(direct, expected);
    }

    /// A text that a check returns fits return data, which holds 1,024 bytes.
    #[test]
    fn a_checked_text_fits_return_data() {
        assert_eq!(MAX_CHECKED_TEXT_LEN, 1_024);
    }

    #[test]
    fn each_bundle_form_keeps_its_code() {
        assert_eq!([BundleForm::Steps.code(), BundleForm::FeeOnly.code()], [0, 1]);
    }
}
