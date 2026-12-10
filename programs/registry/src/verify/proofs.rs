//! Kani harnesses for the comparison that ends the registry's stored-check path. The harness stubs
//! the hash with a model and bounds the lengths of its inputs. Run it from `intents/programs` with
//! `cargo kani -p registry -Z stubbing`. The bunker holds the harness of the owner's signature.

use alloc::vec::Vec;

use super::program_recipe::Hashed;

const SECTION_MAX: usize = 8;

#[kani::proof]
#[kani::stub(anchor_lang::sha256, injective_hash)]
#[kani::unwind(33)]
fn stored_check_accepts_only_the_expected_section() {
    let expected: [u8; SECTION_MAX] = kani::any();
    let actual: [u8; SECTION_MAX] = kani::any();
    let (expected, actual) = (any_prefix(&expected), any_prefix(&actual));

    let hashed = Hashed {
        num_instructions: 1,
        instructions_hash: injective_hash(expected),
        signers: Vec::new(),
        outputs: Vec::new(),
    };

    assert_eq!(hashed.check_section(actual).is_ok(), actual == expected);
}

/// Up to `N` symbolic bytes.
fn any_prefix<const N: usize>(bytes: &[u8; N]) -> &[u8] {
    bytes.split_at(kani::any_where(|len: &usize| *len <= N)).0
}

/// SHA-256 as an injective function: the length, then the bytes. It is injective up to 31 bytes.
fn injective_hash(bytes: &[u8]) -> [u8; 32] {
    kani::assert(bytes.len() < 32, "the input fits the injective model");
    let length = u8::try_from(bytes.len()).unwrap_or(u8::MAX);
    let mut digest = core::iter::once(length).chain(bytes.iter().copied());

    core::array::from_fn(|_| digest.next().unwrap_or(0))
}
