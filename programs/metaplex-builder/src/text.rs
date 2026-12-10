//! The borsh strings of Metaplex accounts, as the outputs hold them.

/// A borsh string, and the bytes after it.
pub(crate) struct BorshText<'a> {
    pub text: &'a [u8],
    pub rest: &'a [u8],
}

pub(crate) fn borsh_text(bytes: &[u8]) -> Option<BorshText<'_>> {
    let len = usize::try_from(u32::from_le_bytes(*bytes.first_chunk::<4>()?)).ok()?;

    let (text, rest) = bytes.get(4..)?.split_at_checked(len)?;

    Some(BorshText { text, rest })
}

/// Token Metadata pads strings with zero bytes.
pub(crate) fn utf8_text(text: &[u8]) -> Result<&str, core::str::Utf8Error> {
    let unpadded = text.iter().rposition(|byte| *byte != 0).map_or(&[][..], |last| text.get(..=last).unwrap_or(text));

    core::str::from_utf8(unpadded)
}
