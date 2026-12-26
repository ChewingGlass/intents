//! Kani proofs of the encoder. Run them with `cargo kani -p intents-base58`.
//!
//! For every input: no step panics or overflows, the text has 32 to 44 characters, and the digits
//! have one leading `1` for each leading zero byte. Each digit prints as five characters of the
//! alphabet, with the leading `1` characters that `leading_ones` counts. CBMC does not finish a
//! proof that each digit prints as its value, or a comparison with a reference encoder. The tests
//! cover both, on each single bit, on each count of leading zero bytes, and on random bytes.

use crate::{digit_chars, encode_32, leading_ones, radix_digits, BASE, CHAR_WEIGHTS, DIGITS, MAX_LEN, MIN_LEN, RADIX};

fn in_alphabet(char: u8) -> bool {
    matches!(char, b'1'..=b'9' | b'A'..=b'H' | b'J'..=b'N' | b'P'..=b'Z' | b'a'..=b'k' | b'm'..=b'z')
}

/// No input panics, and every text has 32 to 44 characters.
#[kani::proof]
#[kani::solver(cadical)]
#[kani::unwind(46)]
fn every_text_has_32_to_44_characters() {
    let bytes: [u8; 32] = kani::any();

    assert!((MIN_LEN..=MAX_LEN).contains(&encode_32(&bytes).as_bytes().len()));
}

/// Each column fits in a `u64`, each digit is below `RADIX`, and the first is below 58^4, so the
/// first character is `1`.
#[kani::proof]
#[kani::solver(cadical)]
fn every_digit_is_below_the_radix() {
    let bytes: [u8; 32] = kani::any();
    let digits = radix_digits(&bytes);

    assert!(digits[0] < CHAR_WEIGHTS[0]);
    assert!(digits.iter().all(|digit| *digit < RADIX));
}

/// A digit prints as `1` once for each character weight above it, and as five `1` when it is zero.
#[kani::proof]
#[kani::solver(cadical)]
fn a_digit_has_a_1_for_each_weight_above_it() {
    let digit: u64 = kani::any();
    kani::assume(digit < RADIX);

    let chars = digit_chars(digit);
    let ones = chars.iter().take_while(|char| **char == b'1').count();
    let weights_above = CHAR_WEIGHTS.iter().filter(|weight| digit < **weight).count();

    assert!(chars.iter().all(|char| in_alphabet(*char)));
    assert!(ones == if digit == 0 { 5 } else { weights_above });
}

/// `leading_ones` counts five for each zero digit, then the ones of the first other digit.
#[kani::proof]
#[kani::unwind(10)]
fn leading_ones_counts_the_zero_digits_then_the_first_digit() {
    let digits: [u64; DIGITS] = kani::any();
    let zero_digits: usize = kani::any();
    kani::assume(zero_digits <= DIGITS);
    kani::assume(digits.iter().take(zero_digits).all(|digit| *digit == 0));
    kani::assume(digits.get(zero_digits).is_none_or(|digit| *digit != 0 && *digit < RADIX));

    let first_ones = digits.get(zero_digits).map_or(0, |digit| CHAR_WEIGHTS.iter().filter(|w| digit < *w).count());

    assert!(leading_ones(&digits) == zero_digits * 5 + first_ones);
    assert!(BASE.pow(4) == CHAR_WEIGHTS[0]);
}

/// The digits have more leading `1` characters than the bytes have leading zero bytes, and at most
/// 13 more. So the text has one `1` for each zero byte, and 32 to 44 characters.
#[kani::proof]
#[kani::solver(cadical)]
#[kani::unwind(33)]
fn the_digits_have_a_1_for_each_zero_byte() {
    let bytes: [u8; 32] = kani::any();
    let zero_bytes = bytes.iter().take_while(|byte| **byte == 0).count();
    let ones = leading_ones(&radix_digits(&bytes));

    assert!(ones > zero_bytes && ones <= zero_bytes + 13);
}
