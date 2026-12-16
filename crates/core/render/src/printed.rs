//! How a message prints an amount and a string, and how a reader reads each back, on bytes in a
//! caller's buffer. The renderer and the reader call these, and `proofs.rs` proves that each
//! printed form reads back. They allocate nothing, so Kani reasons about them directly.

#[cfg(any(kani, not(target_os = "solana")))]
use intents_spec::template::text::is_token_byte;

/// Writes each byte of `bytes` into `out` from the start, and returns how many it wrote. `None`
/// when `out` is too short.
fn write_all(bytes: impl Iterator<Item = u8>, out: &mut [u8]) -> Option<usize> {
    bytes.enumerate().try_fold(0, |_, (at, byte)| {
        *out.get_mut(at)? = byte;

        at.checked_add(1)
    })
}

/// Writes `digits`, an amount in base units, with the decimal point `decimals` places from the
/// right, and with no trailing zero after it. So `1500000` with 6 decimals is `1.5`.
pub fn write_decimal(digits: &[u8], decimals: usize, out: &mut [u8]) -> Option<usize> {
    let padded_len = digits.len().max(decimals.checked_add(1)?);
    let pad = padded_len.checked_sub(digits.len())?;
    let padded = |at: usize| match at.checked_sub(pad) {
        None => b'0',
        Some(at) => digits.get(at).copied().unwrap_or(b'0'),
    };
    let whole_len = padded_len.checked_sub(decimals)?;
    let fraction_end =
        (whole_len..padded_len).rev().find(|at| padded(*at) != b'0').map_or(whole_len, |last| last.saturating_add(1));
    let point = (fraction_end > whole_len).then_some(b'.');

    write_all((0..whole_len).map(padded).chain(point).chain((whole_len..fraction_end).map(padded)), out)
}

/// Writes the base-unit digits that [`write_decimal`] printed as `text`. `None` for a text that it
/// never prints, such as `1.50`, `01` or `1.`.
#[cfg(any(kani, not(target_os = "solana")))]
pub fn read_decimal(text: &[u8], decimals: usize, out: &mut [u8]) -> Option<usize> {
    let (whole, fraction) = match text.iter().position(|byte| *byte == b'.') {
        Some(dot) => (text.get(..dot)?, Some(text.get(dot.checked_add(1)?..)?)),
        None => (text, None),
    };
    let digits = |part: &[u8]| part.iter().all(u8::is_ascii_digit);
    let whole_canonical = !whole.is_empty() && digits(whole) && (whole.len() == 1 || whole.first() != Some(&b'0'));
    let fraction_canonical = fraction.is_none_or(|fraction| {
        !fraction.is_empty() && fraction.len() <= decimals && digits(fraction) && fraction.last() != Some(&b'0')
    });

    if !whole_canonical || !fraction_canonical {
        return None;
    }

    let fraction = fraction.unwrap_or_default();
    let zeros = core::iter::repeat_n(b'0', decimals.checked_sub(fraction.len())?);
    let all = whole.iter().chain(fraction).copied().chain(zeros);
    let significant = all.clone().skip_while(|byte| *byte == b'0');

    match significant.clone().next() {
        Some(_) => write_all(significant, out),
        None => write_all(core::iter::once(b'0'), out),
    }
}

/// Writes `text` in quotes, with `"` and `\` escaped, so that the quotes end where the text ends.
pub fn write_quoted(text: &[u8], out: &mut [u8]) -> Option<usize> {
    let escaped = text.iter().flat_map(|byte| {
        let escape = matches!(byte, b'"' | b'\\').then_some(b'\\');

        escape.into_iter().chain([*byte])
    });

    write_all(core::iter::once(b'"').chain(escaped).chain(core::iter::once(b'"')), out)
}

/// A string or a label that [`read_printed`] read from the start of a text.
#[cfg(any(kani, not(target_os = "solana")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadText {
    /// The bytes that it wrote to `out`.
    pub len: usize,
    /// The bytes of the text that it read.
    pub consumed: usize,
    pub quoted: bool,
}

/// Reads the string or label at the start of `text`: the longest run of token bytes, or text in
/// quotes with its escapes removed. Writes the string to `out`.
#[cfg(any(kani, not(target_os = "solana")))]
pub fn read_printed(text: &[u8], out: &mut [u8]) -> Option<ReadText> {
    let Some(quoted) = text.strip_prefix(b"\"") else {
        let len = text.iter().position(|byte| !is_token_byte(*byte)).unwrap_or(text.len());
        let token = text.get(..len).filter(|token| !token.is_empty())?;

        return Some(ReadText { len: write_all(token.iter().copied(), out)?, consumed: len, quoted: false });
    };

    let mut len = 0usize;
    let mut escaped = false;

    for (at, byte) in quoted.iter().enumerate() {
        match (escaped, *byte) {
            (false, b'"') => return Some(ReadText { len, consumed: at.checked_add(2)?, quoted: true }),
            (false, b'\\') => escaped = true,
            (_, byte) => {
                *out.get_mut(len)? = byte;
                len = len.checked_add(1)?;
                escaped = false;
            }
        }
    }

    None
}
