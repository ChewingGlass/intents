//! Builds Orca Whirlpool swaps for the `orca.whirlpools.swap` implementation of `token.swap`, and
//! concentrated liquidity positions for the `liquidity.*` interfaces.
//!
//! A swap is one `swap_v2` of an exact input amount through one pool, with a minimum output.
//!
//! - Round 1 asks for the pool, which the data names, with `MoreAccounts`.
//! - Round 2 reads the pool and both mints. The mint owners name the token programs, so the builder
//!   derives the owner's token accounts and asks for them.
//! - Round 3 reads the owner's balance, and creates the output token account when it is missing.
//! - The builder derives the three tick arrays that the swap crosses first, as the Whirlpool program
//!   expects them. A tick array that nobody created is valid, because the program reads it as zeros.
//! - The Whirlpool program refuses an output below the minimum, so the builder reads no tick array.
//! - The System program as a mint is SOL, which the builder wraps and unwraps around the swap.
//!
//! A position is a Whirlpool position at its own position mint, which the holder owns. The builders
//! open one with a deposit, add to it, withdraw a share of it, collect its fees and rewards, and close
//! it. The
//! reads value a position and quote the bounds of a withdrawal and of a collect (`liquidity`).

#![cfg_attr(not(feature = "idl-build"), no_std)]

extern crate alloc;

use anchor_lang::prelude::*;

mod held;
mod instructions;
mod liquidity;
mod observed;
mod position;
mod price;
mod refusal;
mod rewards;
mod share;
mod u256;
mod whirlpool;

pub use instructions::*;
pub use refusal::Refusal;
pub use sdp_intents_orca_ticks::{array_start, tick_array_window, window_holds};

declare_id!("WhrfN9jPK87HKgvgGpNVwykWTXcwXDAnYtgZZCbSv3U");

pub const WHIRLPOOL_PROGRAM: Address = Address::new_from_array(sdp_intents_spec::whirlpool::WHIRLPOOL_PROGRAM.0);

#[program]
pub mod orca_builder {
    use super::*;

    pub fn build_swap_v1(ctx: &mut Context<BuildSwapV1>, args: BuildSwapV1Args<'_>) -> Result<()> {
        instructions::build_swap_v1::handler(ctx, args)
    }

    pub fn build_open_position_v1(
        ctx: &mut Context<BuildOpenPositionV1>,
        args: BuildOpenPositionV1Args<'_>,
    ) -> Result<()> {
        instructions::build_open_position_v1::handler(ctx, args)
    }

    pub fn build_increase_liquidity_v1(
        ctx: &mut Context<BuildIncreaseLiquidityV1>,
        args: BuildIncreaseLiquidityV1Args<'_>,
    ) -> Result<()> {
        instructions::build_increase_liquidity_v1::handler(ctx, args)
    }

    pub fn build_decrease_liquidity_v1(
        ctx: &mut Context<BuildDecreaseLiquidityV1>,
        args: BuildDecreaseLiquidityV1Args<'_>,
    ) -> Result<()> {
        instructions::build_decrease_liquidity_v1::handler(ctx, args)
    }

    pub fn build_collect_fees_v1(
        ctx: &mut Context<BuildCollectFeesV1>,
        args: BuildCollectFeesV1Args<'_>,
    ) -> Result<()> {
        instructions::build_collect_fees_v1::handler(ctx, args)
    }

    pub fn build_close_position_v1(
        ctx: &mut Context<BuildClosePositionV1>,
        args: BuildClosePositionV1Args<'_>,
    ) -> Result<()> {
        instructions::build_close_position_v1::handler(ctx, args)
    }

    pub fn read_position_v1(ctx: &mut Context<ReadPositionV1>, args: ReadPositionV1Args<'_>) -> Result<()> {
        instructions::read_position_v1::handler(ctx, args)
    }

    pub fn quote_decrease_liquidity_v1(
        ctx: &mut Context<QuoteDecreaseLiquidityV1>,
        args: QuoteDecreaseLiquidityV1Args<'_>,
    ) -> Result<()> {
        instructions::quote_decrease_liquidity_v1::handler(ctx, args)
    }

    pub fn quote_collect_fees_v1(
        ctx: &mut Context<QuoteCollectFeesV1>,
        args: QuoteCollectFeesV1Args<'_>,
    ) -> Result<()> {
        instructions::quote_collect_fees_v1::handler(ctx, args)
    }
}
