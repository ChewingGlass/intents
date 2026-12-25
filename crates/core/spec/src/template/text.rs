//! What signed text can hold (`DESIGN.md`, 4.5). A message is printable ASCII on one line, so that
//! no character can look like another. `|` separates the parts of a message, so only the renderer
//! writes it.

/// Whether `bytes` is printable ASCII: a space through `~`.
pub fn signable_value(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| (b' '..=b'~').contains(byte))
}

/// Whether `bytes` can be the literal text of a template, a URL, or a label: printable ASCII with
/// no `|`, `{`, or `}`. Braces enclose the reference of an amount that an earlier step outputs, so
/// only the renderer writes them.
pub fn signable_literal(bytes: &[u8]) -> bool {
    bytes.iter().copied().all(is_literal_byte)
}

/// Whether [`signable_literal`] accepts `byte`.
pub fn is_literal_byte(byte: u8) -> bool {
    (b' '..=b'~').contains(&byte) && !matches!(byte, b'|' | b'{' | b'}')
}

/// Whether a message can print `byte` in a plain token: a letter, a digit, `.`, `_`, `/`, `@`, or
/// `-`. A template's literal after a value starts with no such byte, so each value ends where its
/// token ends.
pub fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'/' | b'@' | b'-')
}

/// Whether a message prints `text` as it is: one or more token bytes, and not `none`, which names
/// an absent value. Any other text prints in quotes.
pub fn is_plain_token(text: &[u8]) -> bool {
    !text.is_empty() && text != b"none" && text.iter().copied().all(is_token_byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_token_holds_no_separator() {
        assert!(is_plain_token(b"chewing.glass/token.transfer@1.0.0"));
        assert!(is_plain_token(b"BONK"));
        assert!(!is_plain_token(b"my vault"));
        assert!(!is_plain_token(b"bob;"));
        assert!(!is_plain_token(b""));
        assert!(!is_plain_token(b"none"));
        assert!(!is_plain_token(b"https://x"));
    }

    #[test]
    fn a_literal_holds_no_separator_and_no_control_character() {
        assert!(signable_literal(b"send 5 USDC to alice"));
        assert!(!signable_literal(b"send || checked onchain"));
        assert!(!signable_literal(b"line\nbreak"));
        assert!(!signable_literal("pay \u{202e}ecila".as_bytes()));
        assert!(!signable_literal(b"{i0}"));
        assert!(signable_value(b"a | b"));
        assert!(!signable_value(b"tab\t"));
    }
}
