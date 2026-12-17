//! The six fixtures of the proof stage. Each is written fully explicit and in shortcut form, and
//! both must compile to the bytes of today's definition. The IDLs in `fixtures/idl` are subsets of
//! the upstream files: the system and Vector Codama trees after `@codama/upgrade`, Pump's Anchor
//! IDL from `pump-fun/pump-public-docs`, and the registry's own Anchor IDL.

use std::path::Path;

use serde_json::{json, Value};

use super::resolve_program;
use crate::catalog::definition_texts;
use crate::diagnostic::Code;
use crate::test_support::publishers;
use crate::Catalog;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");

fn read(path: &str) -> String {
    std::fs::read_to_string(format!("{ROOT}/{path}")).unwrap()
}

/// Every `chewing.glass` interface, and the read implementations that an implementation binds.
fn catalog() -> Catalog {
    let interfaces = definition_texts(Path::new(&format!("{ROOT}/definitions/chewing.glass/interfaces")));
    let mut catalog = publishers();
    for _ in 0..3 {
        interfaces.iter().for_each(|text| drop(catalog.compile_interface(text)));
    }

    catalog.compile_read_implementations(Path::new(&format!("{ROOT}/definitions/chewing.glass/implementations")))
}

fn today(path: &str) -> Vec<u8> {
    catalog()
        .compile_implementation(&read(&format!("definitions/chewing.glass/implementations/{path}")))
        .unwrap()
        .bytes
        .clone()
}

fn resolved(program: &str, idl: Option<&str>) -> Vec<Vec<u8>> {
    let idl = idl.map(|name| read(&format!("fixtures/idl/{name}.json")));
    let compiled = catalog().compile_program(&read(&format!("fixtures/programs/{program}.json")), idl.as_deref());

    compiled
        .unwrap_or_else(|report| {
            panic!("{}", report.render(program, &read(&format!("fixtures/programs/{program}.json"))))
        })
        .into_iter()
        .map(|implementation| implementation.bytes)
        .collect()
}

fn assert_both_forms(program: &str, idl: &str, documents: &[&str]) {
    let expected: Vec<Vec<u8>> = documents.iter().map(|path| today(path)).collect();

    assert_eq!(resolved(&format!("{program}.explicit"), None), expected, "{program} explicit");
    assert_eq!(resolved(&format!("{program}.shortcut"), Some(idl)), expected, "{program} shortcut");
}

#[test]
fn system_transfer_compiles_to_todays_bytes() {
    assert_both_forms("system", "system", &["system/token/transfer.json"]);
}

#[test]
fn vector_close_and_close_nonce_compile_to_todays_bytes() {
    assert_both_forms("vector", "vector", &["vector/account/close.json", "vector/account/closeNonce.json"]);
}

#[test]
fn registry_set_definition_pause_authority_and_set_admin_compile_to_todays_bytes() {
    let documents = ["intents/registry/setDefinitionPauseAuthority/2.0.0.json", "intents/registry/setAdmin.json"];

    assert_both_forms("registry", "registry", &documents);
}

/// Today's Pump file names its accounts by hand, orders its table by kind, and names the program
/// through `{accounts.pump}` where the IDL gives a constant. The shortcut form takes the IDL's order
/// and values, so it compiles to a different document.
#[test]
fn pump_sell_explicit_compiles_to_todays_bytes_and_the_shortcut_compiles() {
    let expected = today("pumpFun/curve/swap/sell.json");

    assert_eq!(resolved("pump.explicit", None), std::slice::from_ref(&expected));
    assert_ne!(resolved("pump.shortcut", Some("pump")), [expected]);
}

fn shortcut(program: &str, edit: impl Fn(&mut Value)) -> Value {
    let mut value: Value = serde_json::from_str(&read(&format!("fixtures/programs/{program}.shortcut.json"))).unwrap();
    edit(&mut value);

    value
}

fn findings(program: &Value, idl: &str) -> Vec<(Code, String)> {
    let idl = read(&format!("fixtures/idl/{idl}.json"));
    let report = resolve_program(&program.to_string(), Some(&idl), &catalog()).unwrap_err();

    report.diagnostics.into_iter().map(|diagnostic| (diagnostic.code, diagnostic.pointer)).collect()
}

#[test]
fn a_key_that_names_nothing_in_the_idl_is_refused_at_that_key() {
    let program = shortcut("registry", |value| {
        value["instructions"]["set_config"]["accounts"] = json!({ "configs": { "writable": false } });
    });

    assert_eq!(
        findings(&program, "registry"),
        [(Code::UnresolvedSlot, "/instructions/set_config/accounts/configs".into())]
    );
}

#[test]
fn an_account_with_no_default_and_no_input_is_refused() {
    let program = shortcut("system", |value| {
        value["instructions"]["transferSol"]["inputs"].as_object_mut().unwrap().remove("to");
    });

    assert_eq!(
        findings(&program, "system"),
        [(Code::UnresolvedSlot, "/instructions/transferSol/accounts/destination".into())]
    );
}

#[test]
fn the_default_message_is_the_display_text_with_the_bound_inputs() {
    let program = shortcut("system", |value| {
        value["instructions"]["transferSol"].as_object_mut().unwrap().remove("message");
    });
    let idl = read("fixtures/idl/system.json");
    let documents = resolve_program(&program.to_string(), Some(&idl), &catalog()).unwrap();

    assert_eq!(documents[0]["message"], "Transfer {inputs.amount} from {inputs.from} to {inputs.to}");
}

#[test]
fn an_explicit_field_overrides_the_idl() {
    let program = shortcut("registry", |value| {
        value["instructions"]["set_definition_pause_authority"]["accounts"] =
            json!({ "config": { "writable": false } });
    });
    let idl = read("fixtures/idl/registry.json");
    let documents = resolve_program(&program.to_string(), Some(&idl), &catalog()).unwrap();

    assert_eq!(
        documents[0]["recipe"]["accounts"][0],
        json!({ "name": "config", "address": documents[0]["recipe"]["accounts"][0]["address"] })
    );
}
