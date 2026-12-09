//! The old layouts against bunker and lookup accounts that devnet held at slot 531267021 on
//! 2026-12-09. Devnet held no bunker with scope entries, so some cases add entries to a devnet
//! bunker. The crate has no property test dependency, so a fixed-seed generator makes the inputs.

use alloc::vec::Vec;

use sdp_intents_bunker_text::{ScopeRule, SCOPE_NAME_CAPACITY};
use sdp_intents_render::base58;
use sdp_intents_spec::Address as SpecAddress;

use super::*;

const ED25519_BUNKER: &[u8] = include_bytes!("../../tests/fixtures/devnet-bunker-ed25519.bin");
const ED25519_LOOKUP: &[u8] = include_bytes!("../../tests/fixtures/devnet-lookup-ed25519.bin");
const ML_DSA_44_BUNKER: &[u8] = include_bytes!("../../tests/fixtures/devnet-bunker-ml-dsa-44.bin");
const ML_DSA_44_LOOKUP: &[u8] = include_bytes!("../../tests/fixtures/devnet-lookup-ml-dsa-44.bin");

const COUNT: core::ops::Range<usize> = 408..412;
const SCOPE_MODE: usize = 8 + 324;
const MIGRATED_TO: core::ops::Range<usize> = 337..369;
const SWEPT: usize = 369;

struct Devnet {
    bunker: &'static [u8],
    lookup: &'static [u8],
    bunker_address: &'static str,
    lookup_address: &'static str,
    owner: &'static str,
    vault: &'static str,
    kind: OwnerKind,
}

const DEVNET: [Devnet; 2] = [
    Devnet {
        bunker: ED25519_BUNKER,
        lookup: ED25519_LOOKUP,
        bunker_address: "3Pe6H3MW3kwziBbZntQ5XTtY4GxW6mPP6aWc9mzEufb2",
        lookup_address: "6pjJiBae2o5tVUto4Mcods7YcZZcq1KwGuf7nAMszwPZ",
        owner: "GsfNSuZFrT2r4xzSndnCSs9tTXwt47etPqU8yFVnDcXd",
        vault: "3Sr7ZQDPtsNkoLpnEyNgZtVyCQrSVuxTWsZHez5onxZT",
        kind: OwnerKind::Ed25519,
    },
    Devnet {
        bunker: ML_DSA_44_BUNKER,
        lookup: ML_DSA_44_LOOKUP,
        bunker_address: "34vg725EqkojugkmrKEXQPG8eAaXckuDjVuswXNb687w",
        lookup_address: "Ak8zxZpRePekYaHsYCNJ4rpWobwg7uHkmhBzH9bzSZQQ",
        owner: "7TQcnSriJbDeKZJcHMBxjPi34fREWwqkxxoLnhrKTd9f",
        vault: "BhmCfWV4FXwjsvenQ7WKkRxePMbMCo371uhJEWym18YF",
        kind: OwnerKind::MlDsa44,
    },
];

fn text(address: &Address) -> alloc::string::String {
    base58(&SpecAddress(address.to_bytes()))
}

fn owner_of(data: &[u8]) -> [u8; 32] {
    *data[8..40].first_chunk::<32>().unwrap()
}

fn bunker_address(owner: &[u8; 32]) -> Address {
    Address::find_program_address(&[LEGACY_BUNKER_SEED, owner], &crate::ID).0
}

fn lookup_address(vault: &Address) -> Address {
    Address::find_program_address(&[LEGACY_LOOKUP_SEED, vault.as_ref()], &crate::ID).0
}

fn entry(name: &str) -> ScopeEntry {
    ScopeEntry::new(&ScopeRule::parse(name).unwrap(), &SpecAddress([7; 32])).unwrap()
}

/// The bunker with `entries` in `mode`, in the order given.
fn with_entries(bunker: &[u8], mode: LegacyScopeMode, entries: &[ScopeEntry]) -> Vec<u8> {
    let mut data = bunker[..COUNT.start].to_vec();
    data[SCOPE_MODE] = mode.get();
    data.extend_from_slice(&u32::try_from(entries.len()).unwrap().to_le_bytes());
    data.extend(entries.iter().flat_map(bytemuck::bytes_of));

    data
}

fn sorted_entries() -> Vec<ScopeEntry> {
    let mut entries: Vec<ScopeEntry> =
        ["org:ore.com", "interface:chewing.glass/token.transfer@^1"].into_iter().map(entry).collect();
    entries.sort_by_key(|entry| entry.key);

    entries
}

#[test]
fn the_discriminators_are_the_anchor_names() {
    assert_eq!(LEGACY_BUNKER_DISCRIMINATOR[..], anchor_lang::sha256(b"account:BunkerV1")[..8]);
    assert_eq!(LEGACY_LOOKUP_DISCRIMINATOR[..], anchor_lang::sha256(b"account:WalletLookupV1")[..8]);
}

/// Each devnet bunker parses at its devnet address, with its owner, kind, vault and lookup.
#[test]
fn each_devnet_bunker_and_lookup_parse() {
    for devnet in DEVNET {
        let address = bunker_address(&owner_of(devnet.bunker));
        let bunker = LegacyBunker::parse(&address, devnet.bunker).unwrap();
        let vault = bunker.vault().unwrap();
        LegacyWalletLookup::parse(&bunker, &lookup_address(&vault), devnet.lookup).unwrap();

        assert_eq!(text(&address), devnet.bunker_address);
        assert_eq!(text(&bunker.owner()), devnet.owner);
        assert_eq!(bunker.owner_kind(), devnet.kind);
        assert_eq!(bunker.scope_mode(), LegacyScopeMode::Open);
        assert!(bunker.entries().is_empty());
        assert_eq!(bunker.maximum(), MessageAge::DEFAULT);
        assert_eq!(bunker.migration(), LegacyMigration::NotMigrated);
        assert_eq!(text(&vault), devnet.vault);
        assert_eq!(text(&lookup_address(&vault)), devnet.lookup_address);
        assert_eq!(devnet.lookup[9..41], bunker.owner().to_bytes());
    }
}

/// A devnet bunker or lookup at any other address refuses, and so does a lookup of another bunker.
#[test]
fn an_account_at_another_address_refuses() {
    let [ed25519, ml_dsa_44] = DEVNET;
    let ed25519_address = bunker_address(&owner_of(ed25519.bunker));
    let ml_dsa_44_address = bunker_address(&owner_of(ml_dsa_44.bunker));
    let other = LegacyBunker::parse(&ml_dsa_44_address, ml_dsa_44.bunker).unwrap();
    let bunker = LegacyBunker::parse(&ed25519_address, ed25519.bunker).unwrap();
    let lookup = lookup_address(&bunker.vault().unwrap());

    assert_eq!(LegacyBunker::parse(&ml_dsa_44_address, ed25519.bunker).err(), Some(LegacyError::WrongAddress));
    assert_eq!(LegacyBunker::parse(&Address::new_unique(), ed25519.bunker).err(), Some(LegacyError::WrongAddress));
    assert_eq!(
        LegacyWalletLookup::parse(&bunker, &Address::new_unique(), ed25519.lookup).err(),
        Some(LegacyError::WrongAddress)
    );
    assert_eq!(LegacyWalletLookup::parse(&other, &lookup, ed25519.lookup).err(), Some(LegacyError::WrongAddress));
    assert_eq!(LegacyWalletLookup::parse(&bunker, &lookup, ed25519.bunker).err(), Some(LegacyError::NotLegacy));
}

#[test]
fn a_bunker_with_entries_in_each_mode_parses() {
    let devnet = &DEVNET[0];
    let address = bunker_address(&owner_of(devnet.bunker));
    let entries = sorted_entries();

    for mode in LegacyScopeMode::ALL {
        let data = with_entries(devnet.bunker, mode, &entries);
        let bunker = LegacyBunker::parse(&address, &data).unwrap();

        assert_eq!(bunker.scope_mode(), mode);
        assert_eq!(bunker.entries(), entries.as_slice());
    }
}

/// Entries out of key order, a count that differs from the entries, and a length that is not a
/// whole number of entries all refuse. The last is what a header of another length looks like.
#[test]
fn a_bad_scope_refuses() {
    let devnet = &DEVNET[0];
    let address = bunker_address(&owner_of(devnet.bunker));
    let mut reversed = sorted_entries();
    reversed.reverse();
    let unsorted = with_entries(devnet.bunker, LegacyScopeMode::Scoped, &reversed);
    let mut wrong_count = with_entries(devnet.bunker, LegacyScopeMode::Scoped, &sorted_entries());
    wrong_count[COUNT].copy_from_slice(&1u32.to_le_bytes());

    assert_eq!(LegacyBunker::parse(&address, &unsorted).err(), Some(LegacyError::BadLength));
    assert_eq!(LegacyBunker::parse(&address, &wrong_count).err(), Some(LegacyError::BadLength));
    for extra in [1, 32, 64, SCOPE_ENTRY_LEN - 1, SCOPE_ENTRY_LEN + 1] {
        let longer = [devnet.bunker, &alloc::vec![0; extra]].concat();
        assert_eq!(LegacyBunker::parse(&address, &longer).err(), Some(LegacyError::BadLength), "{extra}");
    }
}

/// Each migration step reads back, a step moves only forward to the same bunker, and every other
/// reserved byte must stay zero.
#[test]
fn the_migration_steps_read_back_and_move_forward() {
    let devnet = &DEVNET[1];
    let address = bunker_address(&owner_of(devnet.bunker));
    let (to, other) = (Address::new_from_array([9; 32]), Address::new_from_array([8; 32]));
    let mut data = devnet.bunker.to_vec();
    let step = |data: &[u8]| LegacyBunker::parse(&address, data).map(|bunker| bunker.migration());

    assert_eq!(record_migration(&address, &mut data, LegacyMigration::Swept(to)), Err(LegacyError::WrongMigration));
    record_migration(&address, &mut data, LegacyMigration::Migrated(to)).unwrap();
    assert_eq!(data[MIGRATED_TO], [9; 32]);
    assert_eq!(step(&data), Ok(LegacyMigration::Migrated(to)));
    assert_eq!(record_migration(&address, &mut data, LegacyMigration::Migrated(to)), Err(LegacyError::WrongMigration));
    assert_eq!(record_migration(&address, &mut data, LegacyMigration::Swept(other)), Err(LegacyError::WrongMigration));
    record_migration(&address, &mut data, LegacyMigration::Swept(to)).unwrap();
    record_migration(&address, &mut data, LegacyMigration::Swept(to)).unwrap();
    assert_eq!(step(&data), Ok(LegacyMigration::Swept(to)));

    let mut reserved = data.clone();
    reserved[8 + LEGACY_HEADER_LEN - 1] = 1;
    let mut unknown_step = data.clone();
    unknown_step[SWEPT] = 2;
    let mut swept_nowhere = devnet.bunker.to_vec();
    swept_nowhere[SWEPT] = 1;
    assert_eq!(step(&reserved), Err(LegacyError::BadHeader));
    assert_eq!(step(&unknown_step), Err(LegacyError::BadHeader));
    assert_eq!(step(&swept_nowhere), Err(LegacyError::BadHeader));
}

#[test]
fn a_header_value_outside_the_old_layout_refuses() {
    let devnet = &DEVNET[0];
    let address = bunker_address(&owner_of(devnet.bunker));
    let refused = |at: usize, value: &[u8]| {
        let mut data = devnet.bunker.to_vec();
        data[at..at + value.len()].copy_from_slice(value);
        LegacyBunker::parse(&address, &data).err()
    };

    assert_eq!(refused(8 + 32, &[2]), Some(LegacyError::BadHeader));
    assert_eq!(refused(8 + 33, &[2]), Some(LegacyError::BadHeader));
    assert_eq!(refused(SCOPE_MODE, &[4]), Some(LegacyError::BadHeader));
    assert_eq!(refused(8 + 325, &[0; 4]), Some(LegacyError::BadHeader));
    assert_eq!(refused(0, &[0; 8]), Some(LegacyError::NotLegacy));
}

/// A fixed-seed SplitMix64.
struct Generator(u64);

impl Generator {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);

        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, bound: u64) -> usize {
        usize::try_from(self.next().checked_rem(bound).unwrap()).unwrap()
    }

    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        core::array::from_fn(|_| self.next().to_le_bytes()[0])
    }
}

/// Random bytes, every prefix of each fixture, and each fixture with one byte changed never panic.
#[test]
fn arbitrary_bytes_never_panic() {
    let mut generator = Generator(1);
    let address = bunker_address(&owner_of(ED25519_BUNKER));
    let bunker = LegacyBunker::parse(&address, ED25519_BUNKER).unwrap();
    let parse = |data: &[u8]| {
        let _ = LegacyBunker::parse(&address, data);
        let _ = LegacyWalletLookup::parse(&bunker, &address, data);
    };

    for _ in 0..2_000 {
        let len = generator.below(1_200);
        let random: Vec<u8> = (0..len).map(|_| generator.bytes::<1>()[0]).collect();
        parse(&random);
        parse(&[&LEGACY_BUNKER_DISCRIMINATOR[..], &random].concat());
        parse(&[&LEGACY_LOOKUP_DISCRIMINATOR[..], &random].concat());
    }

    for fixture in [ED25519_BUNKER, ED25519_LOOKUP, ML_DSA_44_BUNKER, ML_DSA_44_LOOKUP] {
        (0..=fixture.len()).for_each(|len| parse(&fixture[..len]));
        for at in 0..fixture.len() {
            let mut changed = fixture.to_vec();
            changed[at] ^= 0xff;
            parse(&changed);
        }
    }
}

/// Valid random headers and entries parse back to the same values.
#[test]
fn a_valid_bunker_round_trips() {
    let mut generator = Generator(2);

    for _ in 0..200 {
        let owner = generator.bytes::<32>();
        let (address, bump) = Address::find_program_address(&[LEGACY_BUNKER_SEED, &owner], &crate::ID);
        let (_, vault_bump) = Address::find_program_address(&[LEGACY_VAULT_SEED, &owner], &crate::ID);
        let seconds = 120 + u32::try_from(generator.below(30 * 24 * 60 * 60 - 119)).unwrap();
        let header = LegacyBunkerHeader {
            owner,
            version: LEGACY_VERSION,
            owner_kind: u8::try_from(generator.below(2)).unwrap(),
            epoch: generator.bytes(),
            lanes: core::array::from_fn(|_| generator.bytes()),
            bump,
            vault_bump,
            scope_mode: u8::try_from(generator.below(4)).unwrap(),
            max_message_age: seconds.to_le_bytes(),
            migrated_to: generator.bytes(),
            swept: u8::try_from(generator.below(2)).unwrap(),
            reserved: [0; LEGACY_RESERVED_LEN],
        };
        let mut entries: Vec<ScopeEntry> = (0..generator.below(4))
            .map(|_| ScopeEntry { kind: 1, key: generator.bytes(), name_len: 3, name: [b'a'; SCOPE_NAME_CAPACITY] })
            .collect();
        entries.sort_by_key(|entry| entry.key);
        entries.dedup_by_key(|entry| entry.key);
        let count = u32::try_from(entries.len()).unwrap().to_le_bytes();
        let data =
            [&LEGACY_BUNKER_DISCRIMINATOR[..], bytemuck::bytes_of(&header), &count, bytemuck::cast_slice(&entries)]
                .concat();

        let bunker = LegacyBunker::parse(&address, &data).unwrap();
        assert_eq!(bytemuck::bytes_of(bunker.header), bytemuck::bytes_of(&header));
        assert_eq!(bunker.entries(), entries.as_slice());
        assert_eq!(bunker.owner_kind().get(), header.owner_kind);
        assert_eq!(bunker.maximum().seconds(), seconds);
        assert_eq!(bunker.vault().unwrap(), Address::find_program_address(&[LEGACY_VAULT_SEED, &owner], &crate::ID).0);
    }
}
