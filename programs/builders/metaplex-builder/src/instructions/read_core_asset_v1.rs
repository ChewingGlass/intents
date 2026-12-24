//! `read_core_asset_v1`: a Core asset's owner, name and metadata URI, for the `collectible.metadata`
//! read interface.

use anchor_lang::prelude::*;
use intents_builder::account::{Loaded, ProgramAccount};
use intents_builder::outputs;
use intents_builder::text::borsh_texts;
use intents_builder::Build;

use crate::refusal::{finish, Refusal, Stop};
use crate::text::utf8_text;
use crate::CORE_PROGRAM;

/// The owner follows the key, then the update authority's kind.
const OWNER: core::ops::Range<usize> = 1..33;
const AUTHORITY_KIND_OFFSET: usize = 33;
/// The name follows the update authority. An authority of an address or a collection holds the
/// address after its kind.
const NAME_AFTER_NO_ADDRESS: usize = 34;
const NAME_AFTER_ADDRESS: usize = 66;

pub struct CoreAsset;

impl ProgramAccount for CoreAsset {
    const OWNER: Address = CORE_PROGRAM;
    /// `Key::AssetV1`.
    const DISCRIMINATOR: &'static [u8] = &[1];
}

#[derive(Accounts)]
pub struct ReadCoreAssetV1 {
    pub asset: Loaded<CoreAsset>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadCoreAssetV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadCoreAssetV1>, args: ReadCoreAssetV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let data = ctx.accounts.asset.data()?;

    finish(read_asset(&mut build, &data), build)
}

outputs! {
    /// The outputs of `collectible.metadata`.
    struct AssetOutputs<'a> {
        owner: [u8; 32],
        name: &'a str,
        uri: &'a str,
    }
}

fn read_asset(build: &mut Build<'_>, data: &[u8]) -> core::result::Result<(), Stop> {
    let owner = data.get(OWNER).and_then(|owner| owner.try_into().ok()).ok_or(Refusal::NotACoreAsset)?;
    let name_offset = match data.get(AUTHORITY_KIND_OFFSET) {
        Some(0) => NAME_AFTER_NO_ADDRESS,
        Some(1 | 2) => NAME_AFTER_ADDRESS,
        _ => return Err(Refusal::NotACoreAsset.into()),
    };
    let name_and_uri = data.get(name_offset..).and_then(borsh_texts::<2>).ok_or(Refusal::NotACoreAsset)?;
    let [name, uri] = name_and_uri.texts;
    let text = |bytes| utf8_text(bytes).map_err(|_| Refusal::NotACoreAsset);

    Ok(build.outputs(&AssetOutputs { owner, name: text(name)?, uri: text(uri)? })?)
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(AssetOutputs::FIELDS, "chewing.glass/collectible.metadata");
    }
}
