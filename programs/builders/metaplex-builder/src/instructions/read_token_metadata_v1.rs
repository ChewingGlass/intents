//! `read_token_metadata_v1`: the name, the symbol and the metadata URI of a classic mint's Token
//! Metadata account, and whether the mint is a collectible, for the `token.metadata` read interface.
//! A mint without a Token Metadata account states empty texts.

use anchor_lang::prelude::*;
use intents_builder::account::{Loaded, ProgramAccount};
use intents_builder::programs::TOKEN;
use intents_builder::text::{borsh_texts, TokenMetadataOutputs};
use intents_builder::token::Mint;
use intents_builder::Build;

use crate::text::utf8_text;
use crate::TOKEN_METADATA_PROGRAM;

/// `Key::MetadataV1`, then the update authority and the mint, then the name.
const METADATA_V1: u8 = 4;
const METADATA_MINT: core::ops::Range<usize> = 33..65;
const METADATA_NAME_OFFSET: usize = 65;
/// `Key::MasterEditionV1` and `Key::MasterEditionV2`.
const MASTER_EDITION_KEYS: [u8; 2] = [2, 6];

/// An account of Token Metadata. A burned metadata account stays with no key, so the reader checks
/// the key.
pub struct TokenMetadataState;

impl ProgramAccount for TokenMetadataState {
    const OWNER: Address = TOKEN_METADATA_PROGRAM;
    const DISCRIMINATOR: &'static [u8] = &[];
}

/// The implementation derives `metadata` and `edition` from the mint, as Token Metadata does.
#[derive(Accounts)]
pub struct ReadTokenMetadataV1 {
    #[account(owner = TOKEN)]
    pub mint: Loaded<Mint>,
    pub metadata: Loaded<Option<TokenMetadataState>>,
    pub edition: Loaded<Option<TokenMetadataState>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadTokenMetadataV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadTokenMetadataV1>, args: ReadTokenMetadataV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let Mint { decimals, supply, .. } = Mint::loaded(&ctx.accounts.mint)?;
    let metadata = ctx.accounts.metadata.data_created().filter(|data| {
        data.first() == Some(&METADATA_V1) && data.get(METADATA_MINT) == Some(ctx.accounts.mint.address().as_ref())
    });

    let name_symbol_uri = match &metadata {
        Some(data) => {
            let read = data.get(METADATA_NAME_OFFSET..).and_then(borsh_texts::<3>);
            read.ok_or(ProgramError::InvalidAccountData)?.texts
        }
        None => [&[][..]; 3],
    };

    let edition = ctx.accounts.edition.data_created();
    let master_edition = edition.is_some_and(|data| data.first().is_some_and(|key| MASTER_EDITION_KEYS.contains(key)));
    let collectible = master_edition && decimals == 0 && supply == 1;

    let [name, symbol, uri] = name_symbol_uri;
    let text = |bytes| utf8_text(bytes).map_err(|_| ProgramError::InvalidAccountData);
    build.outputs(&TokenMetadataOutputs { name: text(name)?, symbol: text(symbol)?, uri: text(uri)?, collectible })?;

    Ok(build.finish()?)
}

#[cfg(test)]
mod output_pin {
    use intents_builder::pin::assert_outputs;
    use intents_builder::Outputs;

    use super::*;

    #[test]
    fn the_outputs_are_the_interface_outputs() {
        assert_outputs(TokenMetadataOutputs::FIELDS, "chewing.glass/token.metadata");
    }
}
