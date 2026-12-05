//! `read_metadata_v1`: the name, the symbol and the metadata URI that a Token-2022 mint states in its
//! token metadata extension, for the `token.metadata` read interface. It builds no instructions. A
//! mint without the extension states empty texts.

use anchor_lang::prelude::*;
use sdp_intents_builder::programs::TOKEN_2022;
use sdp_intents_builder::token2022::token_data::{kind, Mint};
use sdp_intents_builder::{Build, BuildError};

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

/// The texts of a token's metadata. A text that is not UTF-8 is empty.
#[derive(Default)]
struct Texts<'a> {
    name: &'a [u8],
    symbol: &'a [u8],
    uri: &'a [u8],
}

pub(crate) fn handler(ctx: &mut Context<ReadMetadataV1>, args: ReadMetadataV1Args<'_>) -> Result<()> {
    let remaining = ctx.remaining_accounts();
    let mut build = Build::new(ctx.program_id, <ReadMetadataV1 as TryAccounts>::HEADER_SIZE, &remaining, args.bumps)?;
    let data = ctx.accounts.mint.account().try_borrow()?;
    let mint = Mint::new(&data).map_err(|_| ProgramError::InvalidAccountData)?;
    let extension = mint.extensions().find(kind::TOKEN_METADATA).map_err(|_| ProgramError::InvalidAccountData)?;
    let texts = extension.and_then(|value| texts(value.get(NAME_OFFSET..)?)).unwrap_or_default();

    let decimals = mint.decimals().map_err(|_| ProgramError::InvalidAccountData)?;
    let supply = data.get(SUPPLY_OFFSET..).and_then(<[u8]>::first_chunk::<8>).copied().map(u64::from_le_bytes);
    let collectible = decimals == 0 && supply == Some(1);

    output_texts(&mut build, &texts)?;
    build.output(&[u8::from(collectible)]);

    Ok(build.finish()?)
}

fn texts(fields: &[u8]) -> Option<Texts<'_>> {
    let (name, rest) = borsh_text(fields)?;
    let (symbol, rest) = borsh_text(rest)?;
    let (uri, _) = borsh_text(rest)?;

    Some(Texts { name, symbol, uri })
}

/// A borsh string and the bytes after it.
fn borsh_text(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let len = usize::try_from(u32::from_le_bytes(*bytes.first_chunk::<4>()?)).ok()?;

    bytes.get(4..)?.split_at_checked(len)
}

fn output_texts(build: &mut Build<'_>, texts: &Texts<'_>) -> core::result::Result<(), BuildError> {
    for text in [texts.name, texts.symbol, texts.uri] {
        let utf8 = core::str::from_utf8(text).map_or(&[][..], str::as_bytes);
        build.output_bytes(utf8)?;
    }

    Ok(())
}
