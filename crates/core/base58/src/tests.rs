extern crate std;

use std::format;
use std::string::String;
use std::vec::Vec;

use proptest::prelude::*;

use super::*;

fn text(bytes: &[u8; 32]) -> String {
    String::from_utf8(encode_32(bytes).as_bytes().to_vec()).unwrap()
}

fn bs58_text(bytes: &[u8; 32]) -> String {
    bs58::encode(bytes).into_string()
}

fn five8_text(bytes: &[u8; 32]) -> String {
    let mut out = [0; five8::BASE58_ENCODED_32_MAX_LEN];
    let len = usize::from(five8::encode_32(bytes, &mut out));

    String::from_utf8(out[..len].to_vec()).unwrap()
}

fn decoded(text: &str) -> [u8; 32] {
    bs58::decode(text).into_vec().unwrap().try_into().unwrap()
}

#[test]
fn zero_bytes_are_32_ones() {
    assert_eq!(text(&[0; 32]), "11111111111111111111111111111111");
}

#[test]
fn the_largest_value_is_44_characters() {
    assert_eq!(text(&[0xff; 32]), "JEKNVnkbo3jma5nREBBJCDoXFVeKkD56V3xKrvRmWxFG");
    assert_eq!(text(&[0xff; 32]).len(), MAX_LEN);
}

#[test]
fn the_token_program_encodes_from_its_bytes() {
    let token = [
        6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237, 95, 91, 55,
        145, 58, 140, 245, 133, 126, 255, 0, 169,
    ];

    assert_eq!(text(&token), "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
}

#[test]
fn known_mainnet_addresses_encode_as_solana_writes_them() {
    let addresses = [
        "11111111111111111111111111111111",
        "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
        "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
        "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
        "So11111111111111111111111111111111111111112",
        "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
        "ComputeBudget111111111111111111111111111111",
        "SysvarC1ock11111111111111111111111111111111",
        "Vote111111111111111111111111111111111111111",
    ];

    for address in addresses {
        assert_eq!(text(&decoded(address)), address);
    }
}

/// Every count of leading zero bytes, before a low, a middle and a high byte.
#[test]
fn each_count_of_leading_zero_bytes_matches_the_reference() {
    for byte in [1, 0x80, 0xff] {
        for zeros in 0..=32 {
            let mut bytes = [byte; 32];
            bytes[..zeros].fill(0);

            assert_eq!(text(&bytes), bs58_text(&bytes));
            assert_eq!(text(&bytes).bytes().take_while(|char| *char == b'1').count(), zeros);
        }
    }
}

#[test]
fn each_single_bit_matches_the_reference() {
    for bit in 0..256usize {
        let mut bytes = [0; 32];
        bytes[bit.div_euclid(8)] = 1 << (bit % 8);

        assert_eq!(text(&bytes), bs58_text(&bytes));
    }
}

#[test]
fn the_tables_hold_the_alphabet() {
    let digits: Vec<u8> = (0..58).map(single).collect();

    assert_eq!(digits, ALPHABET);
    assert_eq!(PAIRS[0], *b"11");
    assert_eq!(PAIRS[59], *b"22");
    assert_eq!(PAIRS[3_363], *b"zz");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(20_000))]

    #[test]
    fn random_bytes_match_both_reference_encoders(bytes in any::<[u8; 32]>(), zeros in 0..=32usize) {
        let mut bytes = bytes;
        bytes[..zeros].fill(0);

        prop_assert_eq!(text(&bytes), bs58_text(&bytes));
        prop_assert_eq!(text(&bytes), five8_text(&bytes));
    }

    #[test]
    fn random_bytes_round_trip_through_the_reference_decoder(bytes in any::<[u8; 32]>()) {
        let text = text(&bytes);

        prop_assert!((MIN_LEN..=MAX_LEN).contains(&text.len()));
        prop_assert_eq!(decoded(&text), bytes);
    }
}

/// The Kani proofs read a character's value by its range in the alphabet.
#[test]
fn the_alphabet_is_six_ranges() {
    let ranges = [b'1'..=b'9', b'A'..=b'H', b'J'..=b'N', b'P'..=b'Z', b'a'..=b'k', b'm'..=b'z'];

    assert_eq!(ranges.into_iter().flatten().collect::<Vec<u8>>(), ALPHABET);
}
