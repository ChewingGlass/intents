//! The data of the registry's `check_render_v1` and `check_direct_v1`, which a verifier calls to get
//! the text that the owner must have signed. Each check returns the text as its return data, and
//! writes no account. Every account is a remaining account, readonly, in the caller's order.

#[cfg(not(target_os = "solana"))]
use alloc::vec::Vec;

use super::seeds::{CHECK_DIRECT_V1, CHECK_RENDER_V1};
use crate::invocation::count;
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

wire_code! {
    /// Which checks `check_render_v1` runs. Anchor writes the variant index.
    pub enum TextChecks {
        /// Every check, as if no `execute` followed the text.
        Everything = 0,
        /// The caller runs the registry's `execute` of exactly this call later in the transaction.
        /// The text pass skips what that `execute` checks again: the derivation of each account
        /// and the build of each step.
        WithItsExecute = 1,
    }
}

/// `CheckRenderArgs` with its discriminator. `calls` is `IndexedInstructions` over the remaining
/// accounts.
#[cfg(not(target_os = "solana"))]
pub fn check_render_data(
    principal: &Address,
    form: BundleForm,
    checks: TextChecks,
    calls: &[u8],
) -> Result<Vec<u8>, SpecError> {
    Ok([&check_render_head(principal, form, checks, calls.len())?[..], calls].concat())
}

/// The bytes of [`check_render_data`] before the calls: the discriminator, the principal, the form, the
/// checks and the length of the calls.
#[inline]
pub fn check_render_head(
    principal: &Address,
    form: BundleForm,
    checks: TextChecks,
    calls_len: usize,
) -> Result<[u8; CHECK_RENDER_HEAD_LEN], SpecError> {
    Ok(joined([&CHECK_RENDER_V1, &principal.0, &[form.code(), checks.code()], &count(calls_len)?]))
}

/// `CheckDirectArgs` with its discriminator. `direct` is the borsh `DirectArgs`, which ends the data,
/// so a caller appends the bytes that it received without decoding them.
#[cfg(not(target_os = "solana"))]
pub fn check_direct_data(
    principal: &Address,
    authority: &Address,
    calls: &[u8],
    direct: &[u8],
) -> Result<Vec<u8>, SpecError> {
    Ok([&check_direct_head(principal, authority, calls.len())?[..], calls, direct].concat())
}

/// The bytes of [`check_direct_data`] before the calls: the discriminator, the principal, the authority
/// and the length of the calls.
#[inline]
pub fn check_direct_head(
    principal: &Address,
    authority: &Address,
    calls_len: usize,
) -> Result<[u8; CHECK_DIRECT_HEAD_LEN], SpecError> {
    Ok(joined([&CHECK_DIRECT_V1, &principal.0, &authority.0, &count(calls_len)?]))
}

const COUNT_LEN: usize = core::mem::size_of::<u32>();
pub const CHECK_RENDER_HEAD_LEN: usize = CHECK_RENDER_V1.len() + core::mem::size_of::<Address>() + 2 + COUNT_LEN;
pub const CHECK_DIRECT_HEAD_LEN: usize = CHECK_DIRECT_V1.len() + 2 * core::mem::size_of::<Address>() + COUNT_LEN;
const _: () = assert!(CHECK_RENDER_HEAD_LEN == 46 && CHECK_DIRECT_HEAD_LEN == 76);

/// The fields one after another. The head lengths are the sums of the field sizes, so the fields
/// fill the head.
fn joined<const N: usize>(fields: [&[u8]; 4]) -> [u8; N] {
    let mut head = [0; N];
    let mut rest = head.as_mut_slice();

    for field in fields {
        let Some((slot, after)) = rest.split_at_mut_checked(field.len()) else { break };
        slot.copy_from_slice(field);
        rest = after;
    }

    head
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_check_writes_its_fields_in_order() {
        let render = check_render_data(&Address([1; 32]), BundleForm::FeeOnly, TextChecks::WithItsExecute, &[2]);
        let expected = [&CHECK_RENDER_V1[..], &[1; 32], &[1, 1], &[1, 0, 0, 0, 2]].concat();
        assert_eq!(render.unwrap(), expected);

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

    #[test]
    fn each_text_checks_value_keeps_its_code() {
        assert_eq!([TextChecks::Everything.code(), TextChecks::WithItsExecute.code()], [0, 1]);
    }
}
