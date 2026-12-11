//! Kani harnesses of the admin witness and of the writers that take it. Run them from `programs`
//! with `cargo kani -p bunker -Z stubbing`. They live in `admin`, because only `admin` constructs
//! an `AdminApproved`.
//!
//! Stub: `anchor_lang::find_program_address` is a syscall. [`derives_any_address`] returns any
//! address, and checks the seeds and the program that the bunker passes.

use core::sync::atomic::{AtomicU8, Ordering};

use anchor_lang::prelude::*;
use sdp_intents_bunker_text::{ConfigAuthority, BUNKER_CONFIG_AUTHORITY_OFFSET, BUNKER_HEADER_LEN};
use sdp_intents_owner_schemes::OwnerKind;

use super::admitted;
use crate::state::{BunkerV1, VAULT_SEED};

const OWNER_KIND_AT: usize = 33;

/// The bunker and the vault index that the harness expects the derivation to name, and the
/// address that the stub returned.
static EXPECTED_BUNKER: [AtomicU8; 32] = [const { AtomicU8::new(0) }; 32];
static EXPECTED_INDEX: AtomicU8 = AtomicU8::new(0);
static DERIVED: [AtomicU8; 32] = [const { AtomicU8::new(0) }; 32];

fn store(cells: &[AtomicU8; 32], bytes: &[u8; 32]) {
    cells.iter().zip(bytes).for_each(|(cell, byte)| cell.store(*byte, Ordering::Relaxed));
}

fn load(cells: &[AtomicU8; 32]) -> [u8; 32] {
    cells.each_ref().map(|cell| cell.load(Ordering::Relaxed))
}

/// The runtime's PDA derivation as an unknown function: any address for the bunker's vault seeds.
fn derives_any_address(seeds: &[&[u8]], program: &Address) -> (Address, u8) {
    let index = [EXPECTED_INDEX.load(Ordering::Relaxed)];
    let bunker = load(&EXPECTED_BUNKER);
    kani::assert(*program == crate::ID, "the vault derives under the bunker program");
    let expected: [&[u8]; 3] = [VAULT_SEED, &bunker, &index];
    kani::assert(seeds == expected.as_slice(), "the seeds name the vault of the bunker");

    let derived: [u8; 32] = kani::any();
    store(&DERIVED, &derived);

    (Address::new_from_array(derived), kani::any())
}

/// With no config authority, only the vault at the call's index is admitted. With one, only that
/// key is admitted, whatever the vault.
#[kani::proof]
#[kani::stub(anchor_lang::find_program_address, derives_any_address)]
#[kani::unwind(33)]
fn admits_only_the_config_authority_or_the_vault() {
    let bunker: [u8; 32] = kani::any();
    let signer: [u8; 32] = kani::any();
    let index: u8 = kani::any();
    let config = ConfigAuthority::read(&kani::any());
    store(&EXPECTED_BUNKER, &bunker);
    EXPECTED_INDEX.store(index, Ordering::Relaxed);

    let bunker = Address::new_from_array(bunker);
    let admitted = admitted(config, &bunker, &Address::new_from_array(signer), index).is_some();
    let expected = match config {
        ConfigAuthority::Owner => signer == load(&DERIVED),
        ConfigAuthority::Key(key) => signer == key.0,
    };

    kani::cover!(admitted, "a signer is admitted");
    assert!(admitted == expected);
}

/// Any bunker header, and a witness for the config authority `key`.
fn header_and_witness() -> ([u8; BUNKER_HEADER_LEN], super::AdminApproved) {
    let key = [1; 32];
    let config = ConfigAuthority::Key(sdp_intents_spec::Address(key));
    let signer = Address::new_from_array(key);
    let Some(approved) = admitted(config, &Address::new_from_array([2; 32]), &signer, 0) else {
        panic!("the config authority is admitted");
    };

    (kani::any(), approved)
}

/// `set_owner` writes the owner and its kind, and no other byte of the header. Only an Ed25519 owner
/// that signs gets the proof that the writer takes.
#[kani::proof]
#[kani::unwind(433)]
fn the_owner_writer_changes_only_the_owner() {
    let (before, approved) = header_and_witness();
    let owner: [u8; 32] = kani::any();
    let kind = if kani::any() { OwnerKind::Ed25519 } else { OwnerKind::MlDsa44 };
    let mut bunker: BunkerV1 = bytemuck::cast(before);

    let Some(proven) = super::signed_owner(Address::new_from_array(owner), kind) else {
        assert!(kind == OwnerKind::MlDsa44);
        return;
    };

    kani::cover!(true, "an Ed25519 owner is proven");
    bunker.set_owner(&proven, &approved);
    let after: [u8; BUNKER_HEADER_LEN] = bytemuck::cast(bunker);

    for at in 0..BUNKER_HEADER_LEN {
        let expected = match at {
            0..32 => owner.get(at).copied(),
            OWNER_KIND_AT => Some(kind.get()),
            _ => before.get(at).copied(),
        };
        assert!(after.get(at).copied() == expected);
    }
}

/// `set_config_authority` writes the config authority, and no other byte of the header.
#[kani::proof]
#[kani::unwind(433)]
fn the_config_authority_writer_changes_only_the_config_authority() {
    let (before, approved) = header_and_witness();
    let key = ConfigAuthority::read(&kani::any());
    let mut bunker: BunkerV1 = bytemuck::cast(before);

    bunker.set_config_authority(key, &approved);
    let after: [u8; BUNKER_HEADER_LEN] = bytemuck::cast(bunker);
    let stored = key.stored();
    let field = BUNKER_CONFIG_AUTHORITY_OFFSET..BUNKER_CONFIG_AUTHORITY_OFFSET + 32;

    for at in 0..BUNKER_HEADER_LEN {
        let expected = match field.contains(&at) {
            true => stored.get(at - BUNKER_CONFIG_AUTHORITY_OFFSET).copied(),
            false => before.get(at).copied(),
        };
        assert!(after.get(at).copied() == expected);
    }
}
