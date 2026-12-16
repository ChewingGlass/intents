//! The program's entrypoint. Vector's `Initialize` calls `Expand` with the Vector account and no
//! data, so no Anchor discriminator can match it. This entrypoint answers `Expand` and sends every
//! other instruction to Anchor's dispatch.
#![cfg(target_os = "solana")]
#![allow(unsafe_code, reason = "an entrypoint reads the runtime's input region")]

use core::mem::MaybeUninit;

use anchor_lang::prelude::*;
use anchor_lang::AccountCursor;

anchor_lang::pinocchio::default_allocator!();
anchor_lang::pinocchio::default_panic_handler!();

/// # Safety
///
/// The loader calls it with the input region and the instruction data, as SIMD-0321 lays them out.
#[no_mangle]
pub unsafe extern "C" fn entrypoint(input: *mut u8, instruction_data: *const u8) -> u64 {
    // SAFETY: the loader writes the length of the instruction data in the 8 bytes before it.
    let data_len = unsafe { instruction_data.sub(8).cast::<u64>().read_unaligned() };
    if data_len != 0 {
        // SAFETY: the arguments are the loader's, unchanged.
        return unsafe { crate::__anchor_dispatch(input, instruction_data) };
    }

    // SAFETY: the input region starts with the number of accounts.
    let account_count = unsafe { input.cast::<u64>().read_unaligned() };
    if account_count != 1 {
        return u64::from(ProgramError::InvalidInstructionData);
    }

    let mut lookup = [MaybeUninit::<AccountView>::uninit()];
    // SAFETY: the region holds one account, and the cursor writes its view to `lookup`.
    let vector = unsafe { AccountCursor::new(input, lookup.as_mut_ptr().cast()).next() };

    match crate::verifier::instructions::expand::<crate::Scheme>(&vector) {
        Ok(()) => 0,
        Err(error) => u64::from(error),
    }
}
