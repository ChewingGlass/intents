use alloc::string::ToString;
use alloc::vec::Vec;

use proptest::prelude::*;
use sdp_intents_spec::wire::{DocumentIdV1, PodU16, SemverV1};

use super::*;
use crate::{BunkerNonces, MessageAge};

const PUBLISHER: Address = Address([7; 32]);

fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The hash input of each kind, byte for byte: the tag, the kind, the organization's account, the
/// SHA-256 of the name, and the version rule as little-endian `u16`s.
#[test]
fn the_key_inputs_are_pinned() {
    let name_hash = sha256(b"token.transfer");
    let organization = [SCOPE_KEY_TAG, &[1], &PUBLISHER.0].concat();
    let interface = [SCOPE_KEY_TAG, &[2], &PUBLISHER.0, &name_hash, &[1, 0]].concat();
    let implementation = [SCOPE_KEY_TAG, &[3], &PUBLISHER.0, &name_hash, &[1, 0], &[2, 0], &[3, 1]].concat();

    assert_eq!(SCOPE_KEY_TAG, b"sdp-bunker/scope/v1");
    assert_eq!(organization_key(&PUBLISHER), sha256(&organization));
    assert_eq!(interface_key(&PUBLISHER, &name_hash, 1), sha256(&interface));
    let version = ExactVersion { major: 1, minor: 2, patch: 259 };
    assert_eq!(implementation_key(&PUBLISHER, &name_hash, version), sha256(&implementation));
    assert_eq!(hex(&organization_key(&PUBLISHER)), "b4d41b1ffd782f33e9e9a567ecd7d3ac1a9759e6a61bdda8f59188c8dd6c8b2e");
}

#[test]
fn a_rule_parses_only_in_its_canonical_form() {
    let interface = ScopeRule::parse("interface:chewing.glass/token.transfer@^1").unwrap();
    assert_eq!(interface, ScopeRule::Interface { organization: "chewing.glass", name: "token.transfer", major: 1 });
    let exact = ScopeRule::parse("impl:chewing.glass/orca.whirlpools.swap@1.0.4").unwrap();
    assert_eq!(exact.kind(), ScopeKind::Implementation);
    assert_eq!(ScopeRule::parse("org:ore.com").unwrap(), ScopeRule::Organization { organization: "ore.com" });

    for refused in [
        "interface:chewing.glass/token.transfer@^01",
        "impl:chewing.glass/orca.whirlpools.swap@1.00.4",
        "impl:chewing.glass/orca.whirlpools.swap@+1.0.4",
    ] {
        assert!(ScopeRule::parse(refused).is_err(), "{refused}");
    }

    for refused in [
        "",
        "org:",
        "org:a/b",
        "chewing.glass/token.transfer@^1",
        "interface:chewing.glass/token.transfer@1",
        "interface:chewing.glass/token.transfer@^70000",
        "impl:chewing.glass/orca.whirlpools.swap@1.0",
        "impl:chewing.glass/orca.whirlpools.swap@1.0.4.5",
        "impl:chewing.glass/orca whirlpools.swap@1.0.4",
        "impl:chewing.glass@1.0.4",
        "Org:ore.com",
    ] {
        assert_eq!(ScopeRule::parse(refused), Err(ScopeError::BadName), "{refused}");
    }
}

/// The key of a rule from its name equals the key of the ids that a version account holds.
#[test]
fn a_rules_key_is_one_of_its_implementations_candidates() {
    let implementation = id(b"orca.whirlpools.swap", [1, 0, 4]);
    let implements = id(b"token.swap", [1, 3, 0]);
    let candidates = candidate_keys(&implementation, &implements);

    let rules =
        ["org:chewing.glass", "interface:chewing.glass/token.swap@^1", "impl:chewing.glass/orca.whirlpools.swap@1.0.4"];
    for (rule, candidate) in rules.iter().zip(&candidates) {
        assert_eq!(ScopeRule::parse(rule).unwrap().key(&PUBLISHER), *candidate, "{rule}");
    }

    for other in [
        "org:ore.com",
        "interface:chewing.glass/token.swap@^2",
        "interface:chewing.glass/token.transfer@^1",
        "impl:chewing.glass/orca.whirlpools.swap@1.0.5",
    ] {
        let rule = ScopeRule::parse(other).unwrap();
        let publisher = match rule.organization() {
            "chewing.glass" => PUBLISHER,
            _ => Address([8; 32]),
        };
        assert!(!candidates.contains(&rule.key(&publisher)), "{other}");
    }
}

fn id(name: &[u8], [major, minor, patch]: [u16; 3]) -> DocumentIdV1 {
    DocumentIdV1 {
        publisher: PUBLISHER,
        name_hash: sha256(name),
        version: SemverV1 { major: PodU16::new(major), minor: PodU16::new(minor), patch: PodU16::new(patch) },
    }
}

#[test]
fn an_entry_holds_its_name_up_to_the_capacity() {
    let rule = ScopeRule::parse("interface:chewing.glass/token.transfer@^1").unwrap();
    let entry = ScopeEntry::new(&rule, &PUBLISHER).unwrap();
    assert_eq!(entry.name(), Some("interface:chewing.glass/token.transfer@^1"));
    assert_eq!(entry.kind, 2);
    assert_eq!(entry.key, rule.key(&PUBLISHER));

    let longest = format!("org:{}", "a".repeat(SCOPE_NAME_CAPACITY - 4));
    assert!(ScopeEntry::new(&ScopeRule::parse(&longest).unwrap(), &PUBLISHER).is_ok());
    let longer = format!("org:{}", "a".repeat(SCOPE_NAME_CAPACITY - 3));
    assert_eq!(ScopeEntry::new(&ScopeRule::parse(&longer).unwrap(), &PUBLISHER), Err(ScopeError::NameTooLong));
}

#[test]
fn a_mode_only_moves_to_a_stricter_one() {
    for from in ScopeMode::ALL {
        for to in ScopeMode::ALL {
            let allowed = from != ScopeMode::Frozen && to.get() >= from.get();
            assert_eq!(from.may_become(to), allowed, "{from:?} to {to:?}");
        }
    }

    assert_eq!(ScopeMode::ALL.map(ScopeMode::may_add), [true, true, false, false]);
    assert_eq!(ScopeMode::ALL.map(ScopeMode::may_remove), [true, true, true, false]);
    assert_eq!(ScopeMode::ALL.map(ScopeMode::checks_intents), [false, true, true, true]);
    assert_eq!(ScopeMode::try_from(4), Err(ScopeError::BadMode));
}

#[test]
fn the_scope_text_names_every_change() {
    let nonce = BunkerNonces::opened(&Address([3; 32]), &[4; 32]).epoch_nonce();
    let window = MessageWindow::new(1_796_398_000, 1_796_398_300, 1_796_398_000, MessageAge::DEFAULT).unwrap();
    let add = [
        ScopeRule::parse("interface:chewing.glass/token.transfer@^1").unwrap(),
        ScopeRule::parse("impl:chewing.glass/orca.whirlpools.swap@1.0.4").unwrap(),
    ];
    let remove = [ScopeRule::parse("org:ore.com").unwrap()];
    let edit = ScopeEdit { add: &add, remove: &remove, mode: ScopeMode::NarrowOnly };
    let effect = ScopeEffect { entries_after: 2, rent: ScopeRent::Charge(890_880) };
    let text = bunker_scope_text("devnet", &Address([9; 32]), &edit, effect, &nonce, window);

    assert_eq!(
        text,
        format!(
            "change the scope of vault {} and cancel every unexecuted text\n\
             remove: org:ore.com\n\
             add: interface:chewing.glass/token.transfer@^1\n\
             add: impl:chewing.glass/orca.whirlpools.swap@1.0.4\n\
             mode: narrow only. Only the intents in the scope run. Entries can only be removed.\n\
             The scope then has 2 entries.\n\
             Rent: up to 0.00089088 SOL from the vault\n\n\
             Network: Devnet\nNonce: {}\nValid: 2026-12-04 15:26:40 to 15:31:40 UTC",
            base58(&Address([9; 32])),
            nonce.text()
        )
    );

    let empty = ScopeEdit { add: &[], remove: &[], mode: ScopeMode::Scoped };
    let effect = ScopeEffect { entries_after: 0, rent: ScopeRent::Unchanged };
    let text = bunker_scope_text("devnet", &Address([9; 32]), &empty, effect, &nonce, window);
    assert!(text.contains("\nThe scope then has no entries, so the vault runs no intent.\n\n"), "{text}");
    let open = ScopeEdit { add: &[], remove: &[], mode: ScopeMode::Open };
    let effect = ScopeEffect { entries_after: 0, rent: ScopeRent::Refund(5) };
    let text = bunker_scope_text("devnet", &Address([9; 32]), &open, effect, &nonce, window);
    assert!(text.contains("\nThe scope then has 0 entries.\nRent: at least 0.000000005 SOL back to the vault"));
}

#[test]
fn the_rent_change_has_a_direction() {
    assert_eq!(ScopeRent::between(10, 10), ScopeRent::Unchanged);
    assert_eq!(ScopeRent::between(10, 15), ScopeRent::Charge(5));
    assert_eq!(ScopeRent::between(15, 10), ScopeRent::Refund(5));
    assert_eq!(bunker_account_len(0), Some(443));
}

#[test]
fn a_stored_scope_reads_the_mode_and_the_entries() {
    let entry = ScopeEntry::new(&ScopeRule::parse("org:ore.com").unwrap(), &PUBLISHER).unwrap();
    let header = crate::BunkerHeaderV1 {
        scope_mode: 2,
        ..crate::BunkerHeaderV1::new(
            &Address([0; 32]),
            sdp_intents_owner_schemes::OwnerKind::Ed25519,
            &Address([1; 32]),
        )
    };
    let mut data = header.account_data(&[entry]).unwrap();

    let scope = StoredScope::parse(&data).unwrap();
    assert_eq!(scope.mode, ScopeMode::NarrowOnly);
    assert_eq!(scope.entries, [entry]);
    data.pop();
    assert!(StoredScope::parse(&data).is_none());
}

fn entry_of(key: [u8; 32]) -> ScopeEntry {
    ScopeEntry { kind: 1, key, name_len: 0, name: [0; SCOPE_NAME_CAPACITY] }
}

proptest! {
    /// Membership by binary search over the sorted entries equals membership by a linear scan.
    #[test]
    fn binary_search_equals_a_linear_scan(
        keys in proptest::collection::btree_set(proptest::array::uniform32(0u8..4), 0..64),
        candidates in proptest::array::uniform3(proptest::array::uniform32(0u8..4)),
    ) {
        let entries: Vec<ScopeEntry> = keys.iter().copied().map(entry_of).collect();
        let linear = candidates.iter().any(|candidate| entries.iter().any(|entry| entry.key == *candidate));

        prop_assert_eq!(permits(&entries, &candidates), linear);
    }

    /// A candidate drawn from the scope is always found.
    #[test]
    fn every_stored_key_is_found(
        keys in proptest::collection::btree_set(proptest::array::uniform32(any::<u8>()), 1..64),
        pick in any::<prop::sample::Index>(),
    ) {
        let entries: Vec<ScopeEntry> = keys.iter().copied().map(entry_of).collect();
        let key = entries[pick.index(entries.len())].key;

        prop_assert!(permits(&entries, &[[0xff; 32], key, [0xfe; 32]]) || key == [0xff; 32]);
    }

    /// Any text parses to a rule that prints the same text, or fails.
    #[test]
    fn a_parsed_rule_prints_its_text(text in "(org:|interface:|impl:)[a-z.0-9/@^]{0,30}") {
        if let Ok(rule) = ScopeRule::parse(&text) {
            prop_assert_eq!(rule.to_string(), text);
        }
    }
}
