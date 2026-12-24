//! The program's entrypoint. The registry's hooks start with the discriminators `GUARD_BEFORE_V2`
//! and `GUARD_AFTER_V2`, and their claim is not borsh, so `crate::route_hook` takes them. Every
//! other instruction goes to Anchor's dispatch.
#![cfg(all(target_os = "solana", not(feature = "cpi")))]
#![allow(unsafe_code, reason = "an entrypoint reads the runtime's input region")]

use core::mem::MaybeUninit;

use anchor_lang::pinocchio::MAX_TX_ACCOUNTS;
use anchor_lang::prelude::*;
use anchor_lang::AccountCursor;
use intents_spec::registry::guard_hook::{GUARD_AFTER_V2, GUARD_BEFORE_V2};

anchor_lang::pinocchio::default_allocator!();
anchor_lang::pinocchio::default_panic_handler!();

/// # Safety
///
/// The loader calls it with the input region and the instruction data, as SIMD-0321 lays them out.
#[no_mangle]
pub unsafe extern "C" fn entrypoint(input: *mut u8, instruction_data: *const u8) -> u64 {
    // SAFETY: the loader writes the length of the instruction data in the 8 bytes before it.
    let data_len = unsafe { instruction_data.sub(8).cast::<u64>().read_unaligned() };
    let Ok(data_len) = usize::try_from(data_len) else { return u64::from(ProgramError::InvalidInstructionData) };
    // SAFETY: the loader writes `data_len` bytes of data there.
    let data = unsafe { core::slice::from_raw_parts(instruction_data, data_len) };
    if !matches!(data.first_chunk(), Some(&GUARD_BEFORE_V2 | &GUARD_AFTER_V2)) {
        // SAFETY: the arguments are the loader's, unchanged.
        return unsafe { crate::__anchor_dispatch(input, instruction_data) };
    }

    // SAFETY: the loader writes the program id right after the data.
    let program_id = unsafe { &*instruction_data.add(data_len).cast::<Address>() };
    // SAFETY: the input region starts with the number of accounts.
    let account_count = unsafe { input.cast::<u64>().read_unaligned() };
    let Ok(account_count) = usize::try_from(account_count) else { return u64::from(ProgramError::InvalidArgument) };
    let mut lookup = [const { MaybeUninit::<AccountView>::uninit() }; MAX_TX_ACCOUNTS];
    // SAFETY: the region holds `account_count` accounts, and the cursor writes their views to `lookup`.
    let mut cursor = unsafe { AccountCursor::new(input, lookup.as_mut_ptr().cast()) };

    match crate::route_hook(program_id, &mut cursor, data, account_count) {
        Ok(()) => 0,
        Err(error) => u64::from(error),
    }
}
