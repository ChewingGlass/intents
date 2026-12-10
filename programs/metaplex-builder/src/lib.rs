//! The reads of Metaplex accounts. It builds no instructions.
//!
//! - `read_token_metadata_v1` reads a classic mint's Token Metadata account for
//!   `chewing.glass/metaplex.tokenMetadata.metadata`. A mint with a master edition, no decimals and a
//!   supply of one is a collectible.
//! - `read_core_asset_v1` reads a Core asset for `chewing.glass/metaplex.core.metadata`.
//!
//! The implementations derive each Token Metadata address, so the builder asks for no accounts.

#![cfg_attr(not(feature = "idl-build"), no_std)]

extern crate alloc;

mod instructions;
pub mod refusal;
mod text;

use anchor_lang::prelude::*;

pub use instructions::*;

declare_id!("MpxydA8J2zRA2LGEGZtXp3jYRnDRTfVXyYLFsY5ABhK");

pub const TOKEN_METADATA_PROGRAM: Address = Address::from_str_const("metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s");
pub const CORE_PROGRAM: Address = Address::from_str_const("CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d");

#[program]
pub mod metaplex_builder {
    use super::*;

    pub fn read_token_metadata_v1(
        ctx: &mut Context<ReadTokenMetadataV1>,
        args: ReadTokenMetadataV1Args<'_>,
    ) -> Result<()> {
        instructions::read_token_metadata_v1::handler(ctx, args)
    }

    pub fn read_core_asset_v1(ctx: &mut Context<ReadCoreAssetV1>, args: ReadCoreAssetV1Args<'_>) -> Result<()> {
        instructions::read_core_asset_v1::handler(ctx, args)
    }
}
