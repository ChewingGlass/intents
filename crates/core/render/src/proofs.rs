//! Kani proofs that each amount and each string that a message prints reads back, so each printed
//! form names one value. Each harness fixes its input length, because a symbolic length grows the
//! problem past what CBMC solves. The round trip of the definitions lint covers longer inputs.
//!
//! Run them with `cargo kani -p intents-render`.

use intents_spec::template::text::{is_plain_token, is_token_byte};

use crate::printed::{read_decimal, read_printed, write_decimal, write_quoted, ReadText};

/// The most decimals that the amount proofs cover.
const DECIMALS: usize = 4;

/// An amount of `N` canonical digits, printed with up to `DECIMALS` decimals, reads back to its
/// digits.
fn amount_reads_back<const N: usize>() {
    let digits: [u8; N] = kani::any();
    kani::assume(digits.iter().all(u8::is_ascii_digit));
    kani::assume(N == 1 || digits.first() != Some(&b'0'));
    let decimals: usize = kani::any();
    kani::assume(decimals <= DECIMALS);

    let mut printed = [0u8; 12];
    let printed_len = write_decimal(&digits, decimals, &mut printed);
    kani::assume(printed_len.is_some());
    let printed = printed.get(..printed_len.unwrap_or(0)).unwrap_or_default();

    let mut read = [0u8; 12];
    let read_len = read_decimal(printed, decimals, &mut read);

    assert!(read_len == Some(N));
    assert!(read.get(..N) == Some(digits.as_slice()));
}

#[kani::proof]
#[kani::unwind(14)]
fn an_amount_of_one_digit_reads_back() {
    amount_reads_back::<1>();
}

#[kani::proof]
#[kani::unwind(14)]
fn an_amount_of_two_digits_reads_back() {
    amount_reads_back::<2>();
}

#[kani::proof]
#[kani::unwind(14)]
fn an_amount_of_three_digits_reads_back() {
    amount_reads_back::<3>();
}

/// A string of `N` printable bytes, printed as a plain token or in quotes, reads back up to its end,
/// when the text after it starts with a byte that no token holds.
fn printed_string_reads_back<const N: usize>() {
    let text: [u8; N] = kani::any();
    kani::assume(text.iter().all(|byte| (b' '..=b'~').contains(byte)));
    let after: u8 = kani::any();
    kani::assume((b' '..=b'~').contains(&after) && !is_token_byte(after));

    let mut printed = [0u8; 12];
    let printed_len = match is_plain_token(&text) {
        true => printed.get_mut(..N).map(|start| start.copy_from_slice(&text)).map(|()| N),
        false => write_quoted(&text, &mut printed),
    };
    kani::assume(printed_len.is_some());
    let printed_len = printed_len.unwrap_or(0);
    if let Some(slot) = printed.get_mut(printed_len) {
        *slot = after;
    }
    let printed = printed.get(..printed_len.saturating_add(1)).unwrap_or_default();

    let mut read = [0u8; 12];
    let found = read_printed(printed, &mut read);

    assert!(matches!(found, Some(ReadText { len, consumed, .. }) if len == N && consumed == printed_len));
    assert!(read.get(..N) == Some(text.as_slice()));
}

#[kani::proof]
#[kani::unwind(14)]
fn an_empty_string_reads_back() {
    printed_string_reads_back::<0>();
}

#[kani::proof]
#[kani::unwind(14)]
fn a_string_of_one_byte_reads_back() {
    printed_string_reads_back::<1>();
}

#[kani::proof]
#[kani::unwind(14)]
fn a_string_of_two_bytes_reads_back() {
    printed_string_reads_back::<2>();
}

#[kani::proof]
#[kani::unwind(14)]
fn a_string_of_four_bytes_reads_back() {
    printed_string_reads_back::<4>();
}
