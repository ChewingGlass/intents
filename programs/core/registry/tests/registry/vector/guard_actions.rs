//! The `solana.org/intents.guard.*` actions that a scope authority signs to configure the scope
//! guard one rule at a time. Each test checks the signed text and the config that the guard stores.
#![allow(clippy::unwrap_used, reason = "the helpers panic like the tests that call them")]

use intents_spec::registry::guard::{Cap, GuardConfig, Unlisted};
use intents_spec::registry::scope::ScopeLock;
use scope_guard::state::{config_address, counter_address};

use super::scope_changes::{rule_entry, ScopeChanges};
use super::*;

const SOL_MINT: &str = "11111111111111111111111111111111";
const GUARD_SO: &[u8] = include_bytes!("../../../../../target/deploy/scope_guard.so");

macro_rules! guard_definitions {
    ($name:literal) => {
        (
            include_str!(concat!(
                "../../../../../../definitions/solana.org/compiled/interfaces/guard/",
                $name,
                ".json"
            )),
            include_str!(concat!(
                "../../../../../../definitions/solana.org/compiled/implementations/intents/guard/",
                $name,
                ".json"
            )),
        )
    };
}

/// A scope whose authority is the wallet's system address, with the guard program loaded.
fn guard_changes(definitions: (&'static str, &'static str)) -> (ScopeChanges, Address, Address) {
    let mut changes = ScopeChanges::new(definitions).unwrap();
    changes.setup.svm.add_program(scope_guard::ID, GUARD_SO).unwrap();
    let scope = changes.payer_scope(vec![rule_entry("org:solana.foundation")]).unwrap();
    let vault = changes.vault();

    (changes, scope, vault)
}

fn stored_config(changes: &ScopeChanges, scope: &Address) -> Vec<u8> {
    let account = changes.setup.svm.get_account(&config_address(scope)).unwrap();

    account.data.into_iter().skip(intents_builder::stored::tail_offset::<scope_guard::state::ConfigV2>()).collect()
}

fn limit_inputs(vault: &Address, scope: &Address, lamports: u64) -> String {
    format!(
        r#"{{"authority":"{vault}","scope":"{scope}","mint":"{SOL_MINT}","amount":"{lamports}","windowSeconds":"60"}}"#
    )
}

#[test]
fn limit_outflow_creates_the_config_with_the_cap_of_one_mint() {
    let (mut changes, scope, vault) = guard_changes(guard_definitions!("limitOutflow"));
    let text = changes.run_named("guard.limitOutflow", &limit_inputs(&vault, &scope, 1_500_000_000)).unwrap();

    assert!(
        text.contains(&format!(
            "cap SOL in scope {scope}: 1.5 may leave at once, refilling evenly over 60 s, so under twice that"
        )),
        "{text}"
    );
    assert!(text.contains("uncapped tokens stay as they were, unlimited in a new guard"), "{text}");
    let bytes = stored_config(&changes, &scope);
    let config = GuardConfig::parse_stored(&bytes).unwrap();
    let sol = intents_spec::Address([0; 32]);
    assert!(matches!(config.cap(&sol).unwrap(), Cap::Rule(rule) if rule.limit.get() == 1_500_000_000));
    assert_eq!(config.unlisted().unwrap(), Unlisted::Unlimited);
    assert_eq!(config.scope().0, scope.to_bytes());
}

/// A `narrowOnly` scope lowers the cap and refuses to raise it.
#[test]
fn limit_outflow_under_a_narrow_only_scope_only_lowers_the_cap() {
    let (mut changes, scope, vault) = guard_changes(guard_definitions!("limitOutflow"));
    changes.run_named("guard.limitOutflow", &limit_inputs(&vault, &scope, 2 * SOL)).unwrap();
    changes.edit_header(&scope, |header| header.lock = ScopeLock::NarrowOnly.into()).unwrap();

    let raised = changes.run_named("guard.limitOutflow", &limit_inputs(&vault, &scope, 3 * SOL)).unwrap_err();
    assert!(raised.is(scope_guard::GuardError::ScopeLocked), "{raised}");
    changes.run_named("guard.limitOutflow", &limit_inputs(&vault, &scope, SOL)).unwrap();
}

/// A config that refuses unlisted mints needs a cap for SOL, which pays the fees.
#[test]
fn block_unlisted_tokens_needs_a_cap_for_sol() {
    let (mut changes, scope, vault) = guard_changes(guard_definitions!("blockUnlistedTokens"));
    let inputs = format!(r#"{{"authority":"{vault}","scope":"{scope}"}}"#);
    let refused = changes.run_named("guard.blockUnlistedTokens", &inputs).unwrap_err();

    assert!(refused.is(scope_guard::GuardError::NoSolCap), "{refused}");
}

/// The guard hashes the named interface to the key of its scope rule, so the step of any provider
/// of `solana.org/token.transfer@^1` meets the delay.
#[test]
fn delay_action_stores_the_key_of_the_named_interface() {
    let (mut changes, scope, vault) = guard_changes(guard_definitions!("delayAction"));
    let publisher = changes.setup.published.organization.address;
    let inputs = format!(
        r#"{{"authority":"{vault}","scope":"{scope}","organization":"solana.org","action":"token.transfer","major":"1","delaySeconds":"3600"}}"#
    );
    let text = changes.run_named("guard.delayAction", &inputs).unwrap();

    assert!(text.contains("each token.transfer major 1 of solana.org"), "{text}");
    let bytes = stored_config(&changes, &scope);
    let config = GuardConfig::parse_stored(&bytes).unwrap();
    let interface = intents_spec::wire::DocumentIdV1 {
        publisher: intents_spec::Address(publisher.to_bytes()),
        name_hash: solana_sha256_hasher::hash(b"token.transfer").to_bytes(),
        version: intents_spec::wire::SemverV1 { major: intents_spec::wire::PodU16::new(1), ..Default::default() },
    };
    let timing = config.timing(&scope_guard::interface_key(&interface)).unwrap().unwrap();
    assert_eq!((timing.delay.get(), timing.cooldown.get()), (3600, 0));
}

/// Anyone may start the counter of a wallet once the scope has a config.
#[test]
fn register_creates_the_counter_of_the_wallet() {
    let (mut changes, scope, vault) = guard_changes(guard_definitions!("register"));
    let inputs = format!(r#"{{"payer":"{vault}","scope":"{scope}","wallet":"{vault}"}}"#);
    let missing = changes.run_named("guard.register", &inputs).unwrap_err();
    assert!(missing.to_string().contains("UninitializedAccount"), "{missing}");

    let authority = changes.setup.payer.insecure_clone();
    changes
        .edit_header(&scope, |header| header.authority = intents_spec::Address(authority.pubkey().to_bytes()))
        .unwrap();
    let rule =
        scope_guard::instructions::MintRuleArgs { mint: Address::default(), window_seconds: 60, mode: 1, limit: SOL };
    let configure = Instruction {
        program_id: scope_guard::ID,
        accounts: vec![
            AccountMeta::new(authority.pubkey(), true),
            AccountMeta::new_readonly(scope, false),
            AccountMeta::new(config_address(&scope), false),
            AccountMeta::new_readonly(Address::default(), false),
        ],
        data: anchor_lang::InstructionData::data(&scope_guard::instruction::SetMintRule { rule }),
    };
    send(&mut changes.setup.svm, &[configure], &[&authority]).unwrap();

    let text = changes.run_named("guard.register", &inputs).unwrap();
    assert!(text.contains("create the guard counter of"), "{text}");
    assert!(changes.setup.svm.get_account(&counter_address(&scope, &vault)).is_some());
}
