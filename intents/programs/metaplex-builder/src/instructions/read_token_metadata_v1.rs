//! `read_token_metadata_v1`: the name, the symbol and the metadata URI of a classic mint's Token
//! Metadata account, and whether the mint is a collectible, for the `token.metadata` read interface.
//! A mint without a Token Metadata account states empty texts.

use anchor_lang::prelude::*;
use sdp_intents_builder::programs::TOKEN;
use sdp_intents_builder::Build;

use crate::text::{borsh_text, utf8_text};
use crate::TOKEN_METADATA_PROGRAM;

/// `Key::MetadataV1`, then the update authority and the mint, then the name.
const METADATA_V1: u8 = 4;
const METADATA_MINT: core::ops::Range<usize> = 33..65;
const METADATA_NAME_OFFSET: usize = 65;
/// `Key::MasterEditionV1` and `Key::MasterEditionV2`.
const MASTER_EDITION_KEYS: [u8; 2] = [2, 6];
const SUPPLY_OFFSET: usize = 36;
const DECIMALS_OFFSET: usize = 44;

/// The implementation derives `metadata` and `edition` from the mint, as Token Metadata does.
#[derive(Accounts)]
pub struct ReadTokenMetadataV1 {
    #[account(owner = TOKEN)]
    pub mint: UncheckedAccount,
    pub metadata: UncheckedAccount,
    pub edition: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadTokenMetadataV1Args<'a> {
    pub bumps: &'a [u8],
}

#[derive(Default)]
struct Texts<'a> {
    name: &'a [u8],
    symbol: &'a [u8],
    uri: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadTokenMetadataV1>, args: ReadTokenMetadataV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build =
        Build::new(ctx.program_id, <ReadTokenMetadataV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let mint = ctx.accounts.mint.account();
    let mint_data = mint.try_borrow()?;
    let metadata = ctx.accounts.metadata.account();
    let metadata_data = metadata.try_borrow()?;

    let texts = if metadata.owned_by(&TOKEN_METADATA_PROGRAM)
        && metadata_data.first() == Some(&METADATA_V1)
        && metadata_data.get(METADATA_MINT) == Some(mint.address().as_ref())
    {
        metadata_data.get(METADATA_NAME_OFFSET..).and_then(texts).ok_or(ProgramError::InvalidAccountData)?
    } else {
        Texts::default()
    };

    let edition = ctx.accounts.edition.account();
    let master_edition = edition.owned_by(&TOKEN_METADATA_PROGRAM)
        && edition.try_borrow()?.first().is_some_and(|key| MASTER_EDITION_KEYS.contains(key));
    let supply = mint_data.get(SUPPLY_OFFSET..).and_then(<[u8]>::first_chunk::<8>).copied().map(u64::from_le_bytes);
    let collectible = master_edition && mint_data.get(DECIMALS_OFFSET) == Some(&0) && supply == Some(1);

    for text in [texts.name, texts.symbol, texts.uri] {
        let text = utf8_text(text).map_err(|_| ProgramError::InvalidAccountData)?;
        build.output_bytes(text.as_bytes())?;
    }

    build.output(&[u8::from(collectible)]);

    Ok(build.finish()?)
}

fn texts(fields: &[u8]) -> Option<Texts<'_>> {
    let name = borsh_text(fields)?;
    let symbol = borsh_text(name.rest)?;
    let uri = borsh_text(symbol.rest)?;

    Some(Texts { name: name.text, symbol: symbol.text, uri: uri.text })
}
