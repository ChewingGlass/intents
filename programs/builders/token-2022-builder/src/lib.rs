//! The builder of `chewing.glass/token2022.transfer`. `build_transfer_v1` returns a Token-2022
//! `transferChecked` from the ATA of `from` to the ATA of `to`, with what the mint's extensions need:
//!
//! - An idempotent create of the destination ATA, whether or not it exists. The rent payer funds a
//!   new one.
//! - A memo before the transfer, when the intent has one. A destination that requires memos and an
//!   intent without one is refused.
//! - The accounts of the transfer hook. They can need `MoreAccounts` rounds (see [`hook`]).
//! - A refusal for each transfer that Token-2022 fails or that the builder does not support (see
//!   [`Refusal`]).
//!
//! The builder library's `token2022` module holds all of it, so other builders can move Token-2022
//! mints the same way.
//!
//! `read_metadata_v1` reads a mint's token metadata extension for `chewing.glass/token2022.metadata`.
//!
//! A transfer fee needs nothing more. `transferChecked` moves `amount` out of the source, and the
//! destination receives `amount` less the fee, which Token-2022 withholds in the destination.

use anchor_lang::prelude::*;

extern crate alloc;

mod instructions;

pub use instructions::*;
pub use intents_builder::token2022::{hook, token_data, Refusal};

declare_id!("Tk22pBzCsdH4AcUTTfqRgUAfNufH5frak16PuJUZxHp");

#[program]
pub mod token_2022_builder {
    use super::*;

    pub fn build_transfer_v1(ctx: &mut Context<BuildTransferV1>, args: BuildTransferV1Args<'_>) -> Result<()> {
        instructions::build_transfer_v1::handler(ctx, args)
    }

    pub fn read_metadata_v1(ctx: &mut Context<ReadMetadataV1>, args: ReadMetadataV1Args<'_>) -> Result<()> {
        instructions::read_metadata_v1::handler(ctx, args)
    }
}
