//! `read_metadata_v1`: the name, the symbol and the metadata URI that a Token-2022 mint states in its
//! token metadata extension, for the `token.metadata` read interface. It builds no instructions. A
//! mint without the extension states empty texts.

use anchor_lang::prelude::*;
use sdp_intents_builder::programs::TOKEN_2022;
use sdp_intents_builder::token2022::token_data::{kind, Mint};
use sdp_intents_builder::Build;

/// The extension holds its update authority and its mint before the name.
const NAME_OFFSET: usize = 64;
const SUPPLY_OFFSET: usize = 36;

#[derive(Accounts)]
pub struct ReadMetadataV1 {
    #[account(owner = TOKEN_2022)]
    pub mint: UncheckedAccount,
}

#[derive(AnchorSerialize, AnchorDeserialize, IdlType)]
pub struct ReadMetadataV1Args<'a> {
    pub bumps: &'a [u8],
}

#[derive(Default)]
struct Texts<'a> {
    name: &'a str,
    symbol: &'a str,
    uri: &'a str,
}

pub(crate) fn handler(ctx: &mut Context<ReadMetadataV1>, args: ReadMetadataV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ReadMetadataV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let data = ctx.accounts.mint.account().try_borrow()?;
    let mint = Mint::new(&data).map_err(|_| ProgramError::InvalidAccountData)?;
    let extension = mint.extensions().find(kind::TOKEN_METADATA).map_err(|_| ProgramError::InvalidAccountData)?;
    let texts = match extension {
        Some(value) => {
            require!(
                value.get(32..NAME_OFFSET) == Some(ctx.accounts.mint.address().as_ref()),
                ProgramError::InvalidAccountData
            );
            value.get(NAME_OFFSET..).and_then(texts).ok_or(ProgramError::InvalidAccountData)?
        }
        None => Texts::default(),
    };

    let decimals = mint.decimals().map_err(|_| ProgramError::InvalidAccountData)?;
    let supply = data.get(SUPPLY_OFFSET..).and_then(<[u8]>::first_chunk::<8>).copied().map(u64::from_le_bytes);
    let collectible = decimals == 0 && supply == Some(1);

    for text in [texts.name, texts.symbol, texts.uri] {
        build.output_bytes(text.as_bytes())?;
    }

    build.output(&[u8::from(collectible)]);

    Ok(build.finish()?)
}

fn texts(fields: &[u8]) -> Option<Texts<'_>> {
    let name = borsh_text(fields)?;
    let symbol = borsh_text(name.rest)?;
    let uri = borsh_text(symbol.rest)?;
    let (count, mut rest) = uri.rest.split_first_chunk::<4>()?;

    for _ in 0..u32::from_le_bytes(*count) {
        let key = borsh_text(rest)?;
        rest = borsh_text(key.rest)?.rest;
    }

    rest.is_empty().then_some(Texts { name: name.text, symbol: symbol.text, uri: uri.text })
}

struct BorshText<'a> {
    text: &'a str,
    rest: &'a [u8],
}

fn borsh_text(bytes: &[u8]) -> Option<BorshText<'_>> {
    let (len, bytes) = bytes.split_first_chunk::<4>()?;
    let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
    let (text, rest) = bytes.split_at_checked(len)?;

    Some(BorshText { text: core::str::from_utf8(text).ok()?, rest })
}
