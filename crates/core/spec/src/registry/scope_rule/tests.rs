use alloc::format;
use alloc::string::{String, ToString};

use crate::wire::{DocumentIdV1, PodU16, SemverV1};
use proptest::prelude::*;
use sha2::{Digest, Sha256};

use super::*;

const PUBLISHER: Address = Address([7; 32]);

struct Sha2;

impl NameHasher for Sha2 {
    fn sha256(parts: &[&[u8]]) -> [u8; 32] {
        parts.iter().fold(Sha256::new(), |hasher, part| hasher.chain_update(part)).finalize().into()
    }
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha2::sha256(&[bytes])
}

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

    assert_eq!(SCOPE_KEY_TAG, b"intents-bunker/scope/v1");
    assert_eq!(organization_key::<Sha2>(&PUBLISHER), sha256(&organization));
    assert_eq!(interface_key::<Sha2>(&PUBLISHER, &name_hash, 1), sha256(&interface));
    let version = SemverV1 { major: PodU16::new(1), minor: PodU16::new(2), patch: PodU16::new(259) };
    assert_eq!(implementation_key::<Sha2>(&PUBLISHER, &name_hash, version), sha256(&implementation));
    assert_eq!(
        hex(&organization_key::<Sha2>(&PUBLISHER)),
        "737625567047ff643c466fa452289826a756a36976058998c8a4b191d291008e"
    );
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
        "impl:chewing.glass/orca.whirlpools.swap@1.2.00",
        "interface:chewing.glass/token.transfer@^00",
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
        "wrapper:chewing.glass/policy.guard@1.0.0",
    ] {
        assert_eq!(ScopeRule::parse(refused), Err(ScopeError::BadName), "{refused}");
    }
}

/// The key of a rule from its name equals the key of the ids that a version account holds.
#[test]
fn a_rules_key_is_one_of_its_implementations_candidates() {
    let implementation = id(b"orca.whirlpools.swap", [1, 0, 4]);
    let implements = id(b"token.swap", [1, 3, 0]);
    let candidates: Vec<_> = candidate_keys::<Sha2>(&implementation, &implements).collect();

    let rules =
        ["org:chewing.glass", "interface:chewing.glass/token.swap@^1", "impl:chewing.glass/orca.whirlpools.swap@1.0.4"];
    for (rule, candidate) in rules.iter().zip(&candidates) {
        assert_eq!(ScopeRule::parse(rule).unwrap().key::<Sha2>(&PUBLISHER), *candidate, "{rule}");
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
        assert!(!candidates.contains(&rule.key::<Sha2>(&publisher)), "{other}");
    }
}

fn id(name: &[u8], [major, minor, patch]: [u16; 3]) -> DocumentIdV1 {
    DocumentIdV1 {
        publisher: PUBLISHER,
        name_hash: sha256(name),
        version: SemverV1 { major: PodU16::new(major), minor: PodU16::new(minor), patch: PodU16::new(patch) },
    }
}

proptest! {
    /// Any text parses to a rule that prints the same text, or fails.
    #[test]
    fn a_parsed_rule_prints_its_text(text in "(org:|interface:|impl:)[a-z.0-9/@^]{0,30}") {
        if let Ok(rule) = ScopeRule::parse(&text) {
            prop_assert_eq!(rule.to_string(), text);
        }
    }

    /// A text parses exactly when it reads as a rule that prints the same text.
    #[test]
    fn a_rule_parses_when_it_prints_its_text(
        text in "(org:|interface:|impl:)[a-z0-9]{1,4}(/[a-z.]{1,6}@\\^?[0+]?[0-9]{1,3}(\\.[0+]?[0-9]{1,2}){0,2})?",
    ) {
        let canonical = ScopeRule::parse_any(&text).is_ok_and(|rule| rule.to_string() == text);

        prop_assert_eq!(ScopeRule::parse(&text).is_ok(), canonical);
    }
}

#[test]
fn an_entry_prefix_names_its_effect_and_prints_back() {
    let cases = [
        ("interface:solana.org/token.transfer@^1", EntryPrefix::Allow, EntryEffect::Allow),
        (
            "limit:interface:solana.org/token.transfer@^1 where to in label book",
            EntryPrefix::Limit,
            EntryEffect::Restrict,
        ),
        ("deny:org:ore.com", EntryPrefix::Deny, EntryEffect::Restrict),
    ];

    for (text, prefix, effect) in cases {
        let (found, rest) = EntryPrefix::split(text);
        assert_eq!((found, found.effect()), (prefix, effect));
        assert_eq!(format!("{}{rest}", found.text()), text);
    }

    let (prefix, rest) = EntryPrefix::split("deny:deny:org:ore.com");
    assert_eq!(prefix, EntryPrefix::Deny);
    assert!(ScopeRule::parse(rest).is_err());
    assert!(ScopeRule::parse(EntryPrefix::split("Deny:org:ore.com").1).is_err());
}
