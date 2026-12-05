//! The borsh strings of Metaplex accounts, as the outputs hold them.

use sdp_intents_builder::{Build, BuildError};

/// A borsh string, and the bytes after it.
pub(crate) fn borsh_text(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let len = usize::try_from(u32::from_le_bytes(*bytes.first_chunk::<4>()?)).ok()?;

    bytes.get(4..)?.split_at_checked(len)
}

/// Adds `text` as a `string` output. Token Metadata pads a text with zero bytes, so they go. A text
/// that is not UTF-8 is empty.
pub(crate) fn output_text(build: &mut Build<'_>, text: &[u8]) -> Result<(), BuildError> {
    let unpadded = text.iter().rposition(|byte| *byte != 0).map_or(&[][..], |last| text.get(..=last).unwrap_or(text));
    let utf8 = core::str::from_utf8(unpadded).map_or(&[][..], str::as_bytes);

    build.output_bytes(utf8)
}
