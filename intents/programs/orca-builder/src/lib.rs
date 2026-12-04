//! Builds Orca Whirlpool swaps for the `orca.whirlpools.swap` implementation of `token.swap`: one
//! `swap_v2` of an exact input amount through one pool, with a minimum output.
//!
//! - Round 1 asks for the pool, which the data names, with `MoreAccounts`.
//! - Round 2 reads the pool and both mints. The mint owners name the token programs, so the builder
//!   derives the owner's token accounts and asks for them.
//! - Round 3 reads the owner's balance, and creates the output token account when it is missing.
//! - The builder derives the three tick arrays that the swap crosses first, as the Whirlpool program
//!   expects them. A tick array that nobody created is valid, because the program reads it as zeros.
//! - The Whirlpool program refuses an output below the minimum, so the builder reads no tick array.
//! - The System program as a mint is SOL, which the builder wraps and unwraps around the swap.

#![cfg_attr(not(feature = "idl-build"), no_std)]

extern crate alloc;

use anchor_lang::prelude::*;

mod instructions;
mod refusal;
mod ticks;
mod whirlpool;

pub use instructions::*;
pub use refusal::Refusal;
pub use ticks::{array_start, tick_array_window, window_holds};

declare_id!("WhrfN9jPK87HKgvgGpNVwykWTXcwXDAnYtgZZCbSv3U");

pub const WHIRLPOOL_PROGRAM: Address = Address::from_str_const("whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc");

#[program]
pub mod orca_builder {
    use super::*;

    pub fn build_swap_v1(ctx: &mut Context<BuildSwapV1>, args: BuildSwapV1Args<'_>) -> Result<()> {
        instructions::build_swap_v1::handler(ctx, args)
    }
}
