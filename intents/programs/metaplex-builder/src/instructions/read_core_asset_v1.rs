//! `read_core_asset_v1`: a Core asset's owner, name and metadata URI, for the `collectible.metadata`
//! read interface.

use anchor_lang::prelude::*;
use sdp_intents_builder::Build;

use crate::refusal::{finish, Refusal, Stop};
use crate::text::{borsh_text, utf8_text};
use crate::CORE_PROGRAM;

/// `Key::AssetV1`, then the owner, then the update authority's kind.
const ASSET_V1: u8 = 1;
const OWNER: core::ops::Range<usize> = 1..33;
const AUTHORITY_KIND_OFFSET: usize = 33;
/// The name follows the update authority. An authority of an address or a collection holds the
/// address after its kind.
const NAME_AFTER_NO_ADDRESS: usize = 34;
const NAME_AFTER_ADDRESS: usize = 66;

#[derive(Accounts)]
pub struct ReadCoreAssetV1 {
    #[account(owner = CORE_PROGRAM)]
    pub asset: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadCoreAssetV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadCoreAssetV1>, args: ReadCoreAssetV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ReadCoreAssetV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let data = ctx.accounts.asset.account().try_borrow()?;

    finish(read_asset(&mut build, &data), build)
}

fn read_asset(build: &mut Build<'_>, data: &[u8]) -> core::result::Result<(), Stop> {
    let owner = data.get(OWNER).filter(|_| data.first() == Some(&ASSET_V1)).ok_or(Refusal::NotACoreAsset)?;
    let name_offset = match data.get(AUTHORITY_KIND_OFFSET) {
        Some(0) => NAME_AFTER_NO_ADDRESS,
        Some(1 | 2) => NAME_AFTER_ADDRESS,
        _ => return Err(Refusal::NotACoreAsset.into()),
    };
    let name = data.get(name_offset..).and_then(borsh_text).ok_or(Refusal::NotACoreAsset)?;
    let uri = borsh_text(name.rest).ok_or(Refusal::NotACoreAsset)?;

    build.output(owner);
    for text in [name.text, uri.text] {
        let text = utf8_text(text).map_err(|_| Refusal::NotACoreAsset)?;
        build.output_bytes(text.as_bytes())?;
    }

    Ok(())
}
