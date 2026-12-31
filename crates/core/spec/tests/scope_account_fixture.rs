//! The bytes of a registry scope account, as the wallet page reads them. The wallet's test reads
//! `fixtures/accounts/registry-scope.hex`, so a change of this layout fails here until the file is
//! recorded again with `RECORD_ACCOUNT_FIXTURES=1 cargo test -p intents-spec --test scope_account_fixture`,
//! and then fails in the wallet until its offsets follow.

use bytemuck::{bytes_of, Zeroable};
use intents_spec::registry::scope::{
    Enforcement, EntryEffect, GuardTarget, Scope, ScopeEntry, ScopeGuardsV1, ScopeHeader, ScopeKind, ScopeLimit,
    ScopeLock, ScopeOp, SCOPE_DISCRIMINATOR, SCOPE_GUARDS_VERSION, SCOPE_VERSION,
};
use intents_spec::wire::{Checked, PodU16, PodU32, PodU64, Reserved};
use intents_spec::{Address, BaseType, ValueType};

const FIXTURE: &str = "../../../fixtures/accounts/registry-scope.hex";

fn address(byte: u8) -> Address {
    Address([byte; 32])
}

fn guard_target(program: u8, config: u8) -> GuardTarget {
    GuardTarget {
        program: address(program),
        config: address(config),
        executor: address(program.wrapping_add(10)),
        executor_bump: 254,
        reserved: Reserved::ZERO,
    }
}

fn entry(rule: &str, limit: Option<ScopeLimit>) -> ScopeEntry {
    let mut entry = ScopeEntry::zeroed();
    entry.rule.iter_mut().zip(rule.bytes()).for_each(|(slot, byte)| *slot = byte);
    entry.rule_len = u8::try_from(rule.len()).unwrap_or_default();
    entry.key = [entry.rule_len; 32];
    if let (Some(limit), Some(slot)) = (limit, entry.limits.first_mut()) {
        *slot = limit;
        entry.limit_count = 1;
    }

    entry
}

/// An own scope, narrow-only, with a delay of 24 hours, a maximum age of 300 seconds, a followed scope, two
/// guards, a minimum version age of one day, a minimum builder age of 216,000 slots and three entries. The
/// second entry has one limit. The third entry is a restriction with the same limit.
fn account() -> Vec<u8> {
    let mut guards = ScopeGuardsV1 { version: SCOPE_GUARDS_VERSION, count: 2, ..ScopeGuardsV1::zeroed() };
    guards.guards = [guard_target(3, 4), guard_target(5, 6), GuardTarget::zeroed(), GuardTarget::zeroed()];
    let header = ScopeHeader {
        version: SCOPE_VERSION,
        lock: Checked::new(ScopeLock::NarrowOnly),
        loosen_delay_hours: PodU16::new(24),
        creator: address(1),
        index: PodU16::new(0),
        authority: address(2),
        maximum_age: PodU32::new(300),
        enforcement: Checked::new(Enforcement::Enforced),
        kind: Checked::new(ScopeKind::Own),
        follows: address(7),
        guards,
        minimum_version_age_seconds: PodU64::new(86_400),
        minimum_builder_age_slots: PodU64::new(216_000),
    };
    let limit = ScopeLimit {
        input: [8; 32],
        value: [9; 32],
        op: Checked::new(ScopeOp::AtMost),
        value_type: Checked::new(ValueType { base: BaseType::U64, array: false }),
        reserved: Reserved::ZERO,
    };
    let restriction = ScopeEntry {
        effect: Checked::new(EntryEffect::Restrict),
        ..entry("interface:chewing.glass/token.transfer@^1", Some(limit))
    };
    let entries =
        [entry("org:solana.org", None), entry("interface:chewing.glass/token.transfer@^1", Some(limit)), restriction];

    [&SCOPE_DISCRIMINATOR[..], bytes_of(&header), &3u32.to_le_bytes(), bytes_of(&entries)].concat()
}

#[test]
fn the_scope_account_matches_the_recorded_bytes() {
    let bytes = account();
    assert!(Scope::parse(&bytes).is_ok(), "the account is a canonical scope");
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);

    if std::env::var_os("RECORD_ACCOUNT_FIXTURES").is_some() {
        std::fs::write(&path, format!("{hex}\n")).unwrap();
    }

    assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), hex);
}
