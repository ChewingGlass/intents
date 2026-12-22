//! The texts of Metaplex accounts, as the outputs hold them.

/// Token Metadata pads strings with zero bytes.
pub(crate) fn utf8_text(text: &[u8]) -> Result<&str, core::str::Utf8Error> {
    let unpadded = text.iter().rposition(|byte| *byte != 0).map_or(&[][..], |last| text.get(..=last).unwrap_or(text));

    core::str::from_utf8(unpadded)
}
