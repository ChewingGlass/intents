//! The borsh strings of token metadata, read in place, and the outputs of `token.metadata`.

use anchor_lang::AnchorSerialize;

/// The outputs of `token.metadata`.
#[derive(AnchorSerialize)]
pub struct TokenMetadataOutputs<'a> {
    pub name: &'a str,
    pub symbol: &'a str,
    pub uri: &'a str,
    pub collectible: bool,
}

/// Consecutive borsh strings, and the bytes after them.
pub struct BorshTexts<'a, const N: usize> {
    pub texts: [&'a [u8]; N],
    pub rest: &'a [u8],
}

/// `None` when a string does not fit in `bytes`. The caller decides if a text is UTF-8.
pub fn borsh_texts<const N: usize>(bytes: &[u8]) -> Option<BorshTexts<'_, N>> {
    let mut texts = [&[][..]; N];
    let mut rest = bytes;

    for text in &mut texts {
        let (len, after_len) = rest.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
        (*text, rest) = after_len.split_at_checked(len)?;
    }

    Some(BorshTexts { texts, rest })
}
