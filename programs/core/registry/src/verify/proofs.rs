//! Kani harnesses for the comparison that ends the registry's stored-check path. The harness stubs
//! the hash with a model and bounds the lengths of its inputs. Run it from `programs` with
//! `cargo kani -p registry -Z stubbing`.

use alloc::vec::Vec;

use intents_spec::{AccountRole, Address as SpecAddress};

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

/// One entry of a builder's section, modelled as its role byte. The builder states `built` and
/// raises it for a signing set of one or two addresses. The registry hashes the running role as it
/// is. An accepted role keeps the writable role, keeps each signer role, and adds the signer role
/// only for an address in the set.
#[kani::proof]
#[kani::stub(anchor_lang::sha256, injective_hash)]
#[kani::unwind(34)]
fn stored_check_accepts_only_the_raised_role_of_a_signing_address() {
    let [first, second] = [SpecAddress(kani::any()), SpecAddress(kani::any())];
    let two: bool = kani::any();
    let address = SpecAddress(kani::any());
    let signs = address == first || (two && address == second);
    let built = AccountRole::new(kani::any(), kani::any());
    let running = AccountRole::new(kani::any(), kani::any());

    let hashed = Hashed {
        num_instructions: 1,
        instructions_hash: injective_hash(&[u8::from(built.signed_if(signs))]),
        signers: Vec::new(),
        outputs: Vec::new(),
    };

    if hashed.check_section(&[u8::from(running)]).is_ok() {
        assert!(running.writable() == built.writable());
        assert!(running.signer() || !built.signer());
        assert!(running == built || signs);
    }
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
