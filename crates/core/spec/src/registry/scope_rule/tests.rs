use alloc::format;
use alloc::string::{String, ToString};

use crate::wire::{DocumentIdV1, PodU16, SemverV1};
use proptest::prelude::*;
use sha2::{Digest, Sha256};

use super::*;

const PUBLISHER: Address = Address([7; 32]);

struct Sha2;

impl NameHasher for Sha2 {
    fn sha256(bytes: &[u8]) -> [u8; 32] {
        Sha256::digest(bytes).into()
    }
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha2::sha256(bytes)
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
    let wrapper = [SCOPE_KEY_TAG, &[4], &PUBLISHER.0, &name_hash, &[1, 0], &[2, 0], &[3, 1]].concat();

    assert_eq!(SCOPE_KEY_TAG, b"intents-bunker/scope/v1");
    assert_eq!(organization_key::<Sha2>(&PUBLISHER), sha256(&organization));
    assert_eq!(interface_key::<Sha2>(&PUBLISHER, &name_hash, 1), sha256(&interface));
    let version = ExactVersion { major: 1, minor: 2, patch: 259 };
    assert_eq!(implementation_key::<Sha2>(&PUBLISHER, &name_hash, version), sha256(&implementation));
    let wrapper_rule = ScopeRule::Wrapper { organization: "chewing.glass", name: "token.transfer", version };
    assert_eq!(wrapper_rule.key::<Sha2>(&PUBLISHER), sha256(&wrapper));
    assert_eq!(wrapper_key::<Sha2>(&id(b"token.transfer", [1, 2, 259])), sha256(&wrapper));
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
    let wrapper = ScopeRule::parse("wrapper:chewing.glass/policy.guard@1.0.0").unwrap();
    assert_eq!(wrapper.kind(), ScopeKind::Wrapper);
    assert_eq!(wrapper.kind().get(), 4);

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
        "wrapper:chewing.glass/policy.guard@^1",
        "wrapper:chewing.glass/policy.guard@1.0",
        "wrapper:chewing.glass",
    ] {
        assert_eq!(ScopeRule::parse(refused), Err(ScopeError::BadName), "{refused}");
    }
}

/// The key of a rule from its name equals the key of the ids that a version account holds.
#[test]
fn a_rules_key_is_one_of_its_implementations_candidates() {
    let implementation = id(b"orca.whirlpools.swap", [1, 0, 4]);
    let implements = id(b"token.swap", [1, 3, 0]);
    let candidates = candidate_keys::<Sha2>(&implementation, &implements);

    let rules = [
        "org:chewing.glass",
        "interface:chewing.glass/token.swap@^1",
        "impl:chewing.glass/orca.whirlpools.swap@1.0.4",
        "wrapper:chewing.glass/orca.whirlpools.swap@1.0.4",
    ];
    for (rule, candidate) in rules.iter().zip(&candidates) {
        assert_eq!(ScopeRule::parse(rule).unwrap().key::<Sha2>(&PUBLISHER), *candidate, "{rule}");
    }

    for other in [
        "org:ore.com",
        "interface:chewing.glass/token.swap@^2",
        "interface:chewing.glass/token.transfer@^1",
        "impl:chewing.glass/orca.whirlpools.swap@1.0.5",
        "wrapper:chewing.glass/orca.whirlpools.swap@1.0.5",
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
    fn a_parsed_rule_prints_its_text(text in "(org:|interface:|impl:|wrapper:)[a-z.0-9/@^]{0,30}") {
        if let Ok(rule) = ScopeRule::parse(&text) {
            prop_assert_eq!(rule.to_string(), text);
        }
    }
}
