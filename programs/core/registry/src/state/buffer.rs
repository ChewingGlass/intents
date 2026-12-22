//! A document on its way to `publish`: the key that writes it, then the bytes. Its address is the PDA
//! of `"buffer"`, the writer, and a `u32` that the writer picks.

use anchor_lang::prelude::*;

use crate::state::tail::TailAccount;

#[account]
pub struct BufferV1 {
    pub authority: Address,
}

/// The largest document, so that a version account fits the 10,240 bytes that one CPI can
/// allocate. `compiler/src/limits.rs` holds the same limit.
pub const MAX_DOCUMENT_LEN: usize = 10_000;

pub type BufferAccount = TailAccount<BufferV1>;

const _: () = assert!(crate::state::tail::tail_offset::<BufferV1>() == 44);
