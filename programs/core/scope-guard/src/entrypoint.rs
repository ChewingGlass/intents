//! The program's entrypoint. Each instruction starts with an 8-byte opcode, which the registry and
//! the clients send. Anchor's dispatch takes one-byte tags only, so `crate::route` sends each
//! administration instruction to its handler. The registry's hooks go through pinocchio's
//! entrypoint, as `crate::route_hook` says.
#![cfg(target_os = "solana")]
#![allow(unsafe_code, reason = "an entrypoint reads the runtime's input region")]

use core::mem::MaybeUninit;

use anchor_lang::pinocchio::entrypoint::process_entrypoint;
use anchor_lang::pinocchio::MAX_TX_ACCOUNTS;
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
    let Ok(data_len) = usize::try_from(data_len) else { return u64::from(ProgramError::InvalidInstructionData) };
    // SAFETY: the loader writes `data_len` bytes of data there.
    let data = unsafe { core::slice::from_raw_parts(instruction_data, data_len) };

    if crate::is_hook(data) {
        // SAFETY: the input region is the loader's, unchanged.
        return unsafe { process_entrypoint::<MAX_TX_ACCOUNTS>(input, crate::route_hook) };
    }

    // SAFETY: the loader writes the program id right after the data.
    let program_id = unsafe { &*instruction_data.add(data_len).cast::<Address>() };
    // SAFETY: the arguments are the loader's, unchanged.
    unsafe { administration(input, program_id, data) }
}

/// # Safety
///
/// `input` is the loader's input region, and `program_id` and `data` are read from it.
#[inline(never)]
unsafe fn administration(input: *mut u8, program_id: &Address, data: &[u8]) -> u64 {
    // SAFETY: the input region starts with the number of accounts.
    let account_count = unsafe { input.cast::<u64>().read_unaligned() };
    let Ok(account_count) = usize::try_from(account_count) else { return u64::from(ProgramError::InvalidArgument) };
    let mut lookup = [const { MaybeUninit::<AccountView>::uninit() }; MAX_TX_ACCOUNTS];
    // SAFETY: the region holds `account_count` accounts, and the cursor writes their views to `lookup`.
    let mut cursor = unsafe { AccountCursor::new(input, lookup.as_mut_ptr().cast()) };

    match crate::route(program_id, &mut cursor, data, account_count) {
        Ok(()) => 0,
        Err(error) => u64::from(error),
    }
}
