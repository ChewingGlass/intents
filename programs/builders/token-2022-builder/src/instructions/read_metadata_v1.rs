//! `read_metadata_v1`: the name, the symbol and the metadata URI that a Token-2022 mint states in its
//! token metadata extension, for the `token.metadata` read interface. It builds no instructions. A
//! mint without the extension states empty texts.

use anchor_lang::prelude::*;
use intents_builder::account::Loaded;
use intents_builder::text::{borsh_texts, TokenMetadataOutputs};
use intents_builder::token2022::Token2022State;
use intents_builder::Build;
use intents_spec::chain::token::{extension, Mint, TOKEN_2022_PROGRAM};

/// The extension holds its update authority and its mint before the name.
const NAME_OFFSET: usize = 64;

#[derive(Accounts)]
pub struct ReadMetadataV1 {
    pub mint: Loaded<Token2022State>,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadMetadataV1Args<'a> {
    pub bumps: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadMetadataV1>, args: ReadMetadataV1Args<'_>) -> Result<()> {
    let mut build = Build::from_context(ctx, args.bumps)?;
    let data = ctx.accounts.mint.data()?;
    let mint = Mint::parse(&TOKEN_2022_PROGRAM, &data).filter(|mint| mint.is_initialized());
    let mint = mint.ok_or(ProgramError::InvalidAccountData)?;
    let metadata = mint.extensions().find(extension::TOKEN_METADATA).map_err(|_| ProgramError::InvalidAccountData)?;
    let texts = match metadata {
        Some(value) => {
            require!(
                value.get(32..NAME_OFFSET) == Some(ctx.accounts.mint.address().as_ref()),
                ProgramError::InvalidAccountData
            );
            value.get(NAME_OFFSET..).and_then(name_symbol_uri).ok_or(ProgramError::InvalidAccountData)?
        }
        None => [&[][..]; 3],
    };

    let decimals = mint.decimals().ok_or(ProgramError::InvalidAccountData)?;
    let supply = mint.supply().ok_or(ProgramError::InvalidAccountData)?;
    let collectible = decimals == 0 && supply == 1;

    let [name, symbol, uri] = texts;
    let text = |bytes| core::str::from_utf8(bytes).map_err(|_| ProgramError::InvalidAccountData);
    build.outputs(&TokenMetadataOutputs { name: text(name)?, symbol: text(symbol)?, uri: text(uri)?, collectible })?;

    Ok(build.finish()?)
}

/// The name, the symbol and the URI. The rest of the extension is pairs of texts.
fn name_symbol_uri(fields: &[u8]) -> Option<[&[u8]; 3]> {
    let read = borsh_texts::<3>(fields)?;
    let (pairs, mut rest) = read.rest.split_first_chunk::<4>()?;

    for _ in 0..u32::from_le_bytes(*pairs) {
        rest = borsh_texts::<2>(rest)?.rest;
    }

    rest.is_empty().then_some(read.texts)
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
