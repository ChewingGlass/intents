//! Base58 of 32 bytes, as Solana writes an address.
//!
//! allow-verbose: the encoder is bignum arithmetic, and each bound that it relies on is stated here.
//!
//! The bytes are eight big-endian 32-bit words. The weight 2^(32k) of each word has eight digits in
//! base `RADIX`, which is 58^5, the largest power of 58 below 2^32. Column d of the value in base
//! `RADIX` is the sum of each word times digit d of its weight. A word is below 2^32 and a digit of
//! a weight below 2^30, so a product is below 2^62. The `const` assertions show that each column,
//! with the carry of the column below it, fits in a `u64`. The carry of the last column is the
//! ninth digit. Each digit is five characters of base 58: one from `ALPHABET` and two from `PAIRS`.
//!
//! The nine digits hold 45 characters. 2^256 is below 58^44, so the first character is always `1`.
//! The text has one `1` for each leading zero byte, then the digits after their leading zeros.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::integer_division, clippy::print_stdout, clippy::print_stderr)]

#[cfg(kani)]
mod proofs;

/// The digits of base 58, in the order of Bitcoin and Solana.
const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
const BASE: u64 = 58;
/// 58^2.
const PAIR_RADIX: u64 = 3_364;
const PAIR_COUNT: usize = 3_364;
/// 58^5.
const RADIX: u64 = 656_356_768;
/// The weights of the first four characters of a digit.
const CHAR_WEIGHTS: [u64; 4] = [RADIX.div_euclid(BASE), PAIR_RADIX * BASE, PAIR_RADIX, BASE];

const WORDS: usize = 8;
const LARGEST_WORD: u64 = u64::MAX >> 32;
/// The digits in base `RADIX` of the weight of the most significant word, 2^224.
const COLUMNS: usize = 8;
/// The digits in base `RADIX` of a value below 2^256.
const DIGITS: usize = 9;
const DIGIT_CHARS: usize = 5;

/// The longest text: 2^256 - 1.
pub const MAX_LEN: usize = 44;
/// The shortest text: 32 zero bytes.
pub const MIN_LEN: usize = 32;

/// `WEIGHTS[column][word]` is digit `column` in base `RADIX` of the weight of `word`.
const WEIGHTS: [[u64; WORDS]; COLUMNS] = weights();
/// `PAIRS[value]` is the two characters of `value` in base 58.
const PAIRS: [[u8; 2]; PAIR_COUNT] = pairs();

const _: () = assert!(RADIX == BASE * BASE * BASE * BASE * BASE && PAIR_RADIX == BASE * BASE && PAIR_COUNT == 58 * 58);
const _: () = assert!(RADIX < 1 << 32 && RADIX * BASE > 1 << 32);
const _: () = assert!(WORDS * 4 == 32 && DIGITS * DIGIT_CHARS == MAX_LEN + 1 && MIN_LEN == 32);
const _: () = assert!(every_column_fits());
const _: () = assert!(digits_of_2_256()[COLUMNS] < BASE * BASE * BASE * BASE);

/// The base58 text of 32 bytes: 32 to 44 characters of the alphabet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoded {
    chars: [[u8; DIGIT_CHARS]; DIGITS],
    start: usize,
}

impl Encoded {
    /// The text, in ASCII.
    pub fn as_bytes(&self) -> &[u8] {
        self.chars.as_flattened().get(self.start..).unwrap_or_default()
    }
}

/// The base58 text of `bytes`.
pub fn encode_32(bytes: &[u8; 32]) -> Encoded {
    let digits = radix_digits(bytes);
    let zero_bytes = bytes.iter().take_while(|byte| **byte == 0).count();
    let start = leading_ones(&digits).saturating_sub(zero_bytes);

    // Nine calls, not `digits.map`: the compiler unrolls them, 56 CU less per address.
    let [d0, d1, d2, d3, d4, d5, d6, d7, d8] = digits;
    let chars = [
        digit_chars(d0),
        digit_chars(d1),
        digit_chars(d2),
        digit_chars(d3),
        digit_chars(d4),
        digit_chars(d5),
        digit_chars(d6),
        digit_chars(d7),
        digit_chars(d8),
    ];

    Encoded { start, chars }
}

/// The count of leading `1` characters that `digits` print as.
fn leading_ones(digits: &[u64; DIGITS]) -> usize {
    let zero_digits = digits.iter().take_while(|digit| **digit == 0).count();
    let first = digits.iter().find(|digit| **digit != 0);
    let zero_chars = first.map_or(0, |first| CHAR_WEIGHTS.iter().filter(|weight| first < weight).count());

    zero_digits.saturating_mul(DIGIT_CHARS).saturating_add(zero_chars)
}

/// The value of `bytes` in base `RADIX`, most significant digit first.
#[allow(clippy::arithmetic_side_effects, reason = "every_column_fits proves that no column overflows")]
fn radix_digits(bytes: &[u8; 32]) -> [u64; DIGITS] {
    let (words, _) = bytes.as_chunks::<4>();
    let word = |bytes: &[u8; 4]| u64::from(u32::from_be_bytes(*bytes));

    let mut carry = 0;
    let [d0, d1, d2, d3, d4, d5, d6, d7] = WEIGHTS.map(|weights| {
        let column = words.iter().zip(weights).fold(carry, |sum, (bytes, weight)| sum + word(bytes) * weight);
        carry = column.div_euclid(RADIX);

        column % RADIX
    });

    [carry, d7, d6, d5, d4, d3, d2, d1, d0]
}

/// The five characters of a digit below `RADIX`.
fn digit_chars(digit: u64) -> [u8; DIGIT_CHARS] {
    let rest = digit.div_euclid(PAIR_RADIX);
    let [c1, c2] = pair(rest);
    let [d1, d2] = pair(digit);

    [single(rest.div_euclid(PAIR_RADIX)), c1, c2, d1, d2]
}

/// The character of `value % 58`.
#[allow(clippy::indexing_slicing, reason = "a value below 58 indexes the 58 characters")]
fn single(value: u64) -> u8 {
    let [index, ..] = (value % BASE).to_le_bytes();

    ALPHABET[usize::from(index)]
}

/// The two characters of `value % 58^2`.
#[allow(clippy::indexing_slicing, reason = "a value below 58^2 indexes the 58^2 pairs")]
fn pair(value: u64) -> [u8; 2] {
    let [low, high, ..] = (value % PAIR_RADIX).to_le_bytes();

    PAIRS[usize::from(u16::from_le_bytes([low, high]))]
}

#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "const evaluation fails the build on a bad index or an overflow"
)]
const fn pairs() -> [[u8; 2]; PAIR_COUNT] {
    let mut table = [[0; 2]; PAIR_COUNT];
    let mut value = 0;

    while value < table.len() {
        table[value] = [ALPHABET[value.div_euclid(58)], ALPHABET[value % 58]];
        value += 1;
    }

    table
}

#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "const evaluation fails the build on a bad index or an overflow"
)]
const fn weights() -> [[u64; WORDS]; COLUMNS] {
    let mut table = [[0; WORDS]; COLUMNS];
    let mut weight = [0; DIGITS];
    weight[0] = 1;
    let mut word = WORDS;

    while word > 0 {
        word -= 1;
        assert!(weight[COLUMNS] == 0);

        let mut column = 0;
        while column < COLUMNS {
            table[column][word] = weight[column];
            column += 1;
        }

        weight = times_2_32(weight);
    }

    table
}

/// 2^256 in base `RADIX`, least significant digit first. `times_2_32` fails the build if it has
/// more than `DIGITS` digits.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "const evaluation fails the build on a bad index or an overflow"
)]
const fn digits_of_2_256() -> [u64; DIGITS] {
    let mut power = [0; DIGITS];
    power[0] = 1;
    let mut word = 0;

    while word < WORDS {
        power = times_2_32(power);
        word += 1;
    }

    power
}

/// `digits` times 2^32, least significant digit first.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "const evaluation fails the build on a bad index or an overflow"
)]
const fn times_2_32(digits: [u64; DIGITS]) -> [u64; DIGITS] {
    let mut product = [0; DIGITS];
    let mut carry = 0;
    let mut at = 0;

    while at < DIGITS {
        let shifted = (digits[at] << 32) + carry;
        product[at] = shifted % RADIX;
        carry = shifted.div_euclid(RADIX);
        at += 1;
    }

    assert!(carry == 0);

    product
}

/// Whether each column of the largest words, with the largest carry, fits in a `u64`. A column
/// below `u64::MAX` carries at most `u64::MAX / RADIX`.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "const evaluation fails the build on a bad index or an overflow"
)]
const fn every_column_fits() -> bool {
    let mut column = 0;

    while column < COLUMNS {
        let mut sum = Some(u64::MAX.div_euclid(RADIX));
        let mut word = 0;

        while word < WORDS {
            sum = match sum {
                Some(sum) => sum.checked_add(LARGEST_WORD * WEIGHTS[column][word]),
                None => None,
            };
            word += 1;
        }

        if sum.is_none() {
            return false;
        }

        column += 1;
    }

    true
}

#[cfg(test)]
mod tests;
