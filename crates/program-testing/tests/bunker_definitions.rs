//! The bunker organization's admin intents compile with the organizations that the tests know.

use sdp_intents_program_testing::{definitions, Documents};

const VAULT: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const OWNER: &str = "9aBcGQ7GmCAqXyJTHWqqMtDGvmx6GDDa4AmBfDNwzVuL";

fn intent(interface: &str, implementation: &str, inputs: &str) -> String {
    format!(
        r#"{{ "spec": "sdp-intents@2", "kind": "intent", "interface": "{interface}@^1", "implementation": "{implementation}@^1", "inputs": {inputs} }}"#
    )
}

#[test]
fn every_admin_intent_compiles() {
    let payer = solana_address::Address::new_from_array([3; 32]);
    let owner = format!(r#"{{ "vault": "{VAULT}", "owner": "{OWNER}", "ownerKind": "1", "expiresAt": "1797000000" }}"#);
    let scope = |list: &str| {
        format!(r#"{{ "vault": "{VAULT}", "{list}": ["org:ore.com"], "mode": "scoped", "maxRent": "1" }}"#)
    };
    let cases = [
        (
            definitions::BUNKER_OWNER_PROPOSE,
            definitions::BUNKER_BUNKER_OWNER_PROPOSE,
            "bunker/owner.propose",
            "bunker/bunker.owner.propose",
            owner,
        ),
        (
            definitions::BUNKER_OWNER_CANCEL_PROPOSAL,
            definitions::BUNKER_BUNKER_OWNER_CANCEL_PROPOSAL,
            "bunker/owner.cancelProposal",
            "bunker/bunker.owner.cancelProposal",
            format!(r#"{{ "vault": "{VAULT}" }}"#),
        ),
        (
            definitions::BUNKER_SETTINGS_CONFIGURE,
            definitions::BUNKER_BUNKER_SETTINGS_CONFIGURE,
            "bunker/settings.configure",
            "bunker/bunker.settings.configure",
            format!(r#"{{ "vault": "{VAULT}", "maxMessageAgeSeconds": "86400" }}"#),
        ),
        (
            definitions::BUNKER_SCOPE_WIDEN,
            definitions::BUNKER_BUNKER_SCOPE_WIDEN,
            "bunker/scope.widen",
            "bunker/bunker.scope.widen",
            scope("add"),
        ),
        (
            definitions::BUNKER_SCOPE_NARROW,
            definitions::BUNKER_BUNKER_SCOPE_NARROW,
            "bunker/scope.narrow",
            "bunker/bunker.scope.narrow",
            format!(r#"{{ "vault": "{VAULT}", "remove": ["org:ore.com"], "mode": "scoped" }}"#),
        ),
        (
            definitions::BUNKER_VAULT_ADD,
            definitions::BUNKER_BUNKER_VAULT_ADD,
            "bunker/vault.add",
            "bunker/bunker.vault.add",
            format!(r#"{{ "vault": "{VAULT}", "index": "1", "maxRent": "4000000" }}"#),
        ),
        (
            definitions::BUNKER_CONFIG_AUTHORITY_SET,
            definitions::BUNKER_BUNKER_CONFIG_AUTHORITY_SET,
            "bunker/configAuthority.set",
            "bunker/bunker.configAuthority.set",
            format!(r#"{{ "vault": "{VAULT}", "configAuthority": "{OWNER}" }}"#),
        ),
    ];

    for (interface, implementation, interface_id, implementation_id, inputs) in cases {
        let intent = intent(interface_id, implementation_id, &inputs);
        let compiled = Documents::compile(&[interface], &[implementation], &intent, &payer);

        assert!(compiled.is_ok(), "{implementation_id}: {:?}", compiled.err());
    }
}
