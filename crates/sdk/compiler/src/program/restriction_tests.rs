//! The named restriction sets of a program file, and the forms of an entry's `restrictions`.

use serde_json::{json, Value};

use super::tests::{catalog, read};
use super::{resolve_program, IdlTexts, ProgramText};
use crate::diagnostic::Code;

const TERMS: &str = "https://example.com/terms";

/// The system program file with the set `terms`, and `restrictions` on its one entry when given.
fn program(restrictions: Option<Value>) -> Value {
    let mut value: Value = serde_json::from_str(&read("fixtures/programs/system.shortcut.json")).unwrap();
    value["restrictions"] = json!({
        "terms": {
            "prohibited": ["US", "CA"],
            "qualifiedOnly": ["GB"],
            "geographicallyRestricted": true,
            "requiresKyc": false,
            "termsUrl": TERMS,
            "reviewedAt": "2026-11-30",
        },
    });

    if let Some(restrictions) = restrictions {
        value["instructions"]["transferSol"]["restrictions"] = restrictions;
    }

    value
}

fn resolved(program: &Value) -> Result<Value, Vec<(Code, String)>> {
    let idl = read("fixtures/idl/system.json");
    let text = program.to_string();
    let documents = resolve_program(ProgramText { text: &text, path: None }, &IdlTexts::main(Some(&idl)), &catalog());

    match documents {
        Ok(documents) => Ok(documents[0].value["restrictions"].clone()),
        Err(report) => Err(report.diagnostics.into_iter().map(|finding| (finding.code, finding.pointer)).collect()),
    }
}

fn terms(prohibited: &[&str], requires_kyc: Value) -> Value {
    json!({
        "prohibited": prohibited,
        "qualifiedOnly": ["GB"],
        "requiresKyc": requires_kyc,
        "requiresKyb": null,
        "geographicallyRestricted": true,
        "protocolScreens": null,
        "termsUrl": TERMS,
        "reviewedAt": "2026-11-30",
    })
}

#[test]
fn an_entry_that_names_nothing_is_not_stated_and_the_key_is_written() {
    assert_eq!(resolved(&program(None)), Ok(json!("notStated")));
    assert_eq!(resolved(&program(Some(json!("notStated")))), Ok(json!("notStated")));
}

#[test]
fn an_entry_names_a_set() {
    assert_eq!(resolved(&program(Some(json!("terms")))), Ok(terms(&["CA", "US"], json!(false))));
}

#[test]
fn use_adds_countries_and_tightens_an_answer() {
    let added = json!({ "use": "terms", "prohibited": ["FR"], "requiresKyc": true });

    assert_eq!(resolved(&program(Some(added))), Ok(terms(&["CA", "FR", "US"], json!(true))));
}

#[test]
fn use_cannot_remove_a_country() {
    let fewer = json!({ "use": "terms", "prohibited": ["US"] });

    assert_eq!(resolved(&program(Some(fewer))), Ok(terms(&["CA", "US"], json!(false))));
}

#[test]
fn use_cannot_loosen_an_answer() {
    let looser = json!({ "use": "terms", "geographicallyRestricted": false });
    let unknown = json!({ "use": "terms", "geographicallyRestricted": null });
    let pointer = "/instructions/transferSol/restrictions/geographicallyRestricted".to_owned();

    assert_eq!(resolved(&program(Some(looser))), Err(vec![(Code::InvalidValue, pointer.clone())]));
    assert_eq!(resolved(&program(Some(unknown))), Err(vec![(Code::InvalidValue, pointer)]));
}

#[test]
fn use_states_no_terms_of_its_own() {
    let own_terms = json!({ "use": "terms", "termsUrl": TERMS });
    let pointer = "/instructions/transferSol/restrictions/termsUrl".to_owned();

    assert_eq!(resolved(&program(Some(own_terms))), Err(vec![(Code::UnknownKey, pointer)]));
}

#[test]
fn an_unknown_set_is_refused() {
    let pointer = "/instructions/transferSol/restrictions".to_owned();
    let use_pointer = format!("{pointer}/use");

    assert_eq!(resolved(&program(Some(json!("other")))), Err(vec![(Code::UnknownReference, pointer)]));
    assert_eq!(resolved(&program(Some(json!({ "use": "other" })))), Err(vec![(Code::UnknownReference, use_pointer)]));
}

#[test]
fn an_entry_states_its_own_object() {
    let own = json!({ "prohibited": ["US", "CA"], "qualifiedOnly": ["GB"], "requiresKyc": false, "geographicallyRestricted": true, "termsUrl": TERMS, "reviewedAt": "2026-11-30" });

    assert_eq!(resolved(&program(Some(own))), Ok(terms(&["CA", "US"], json!(false))));
}

#[test]
fn a_program_with_a_set_compiles_the_restrictions_into_the_document() {
    let program = program(Some(json!("terms"))).to_string();
    let idl = read("fixtures/idl/system.json");
    let compiled = catalog().compile_program(&program, Some(&idl)).unwrap();
    let implementation = intents_spec::Implementation::parse(&compiled.implementations[0].bytes).unwrap();

    let Ok(intents_spec::Restrictions::Stated(stated)) = implementation.restrictions() else {
        panic!("the restrictions are not stated")
    };

    assert_eq!(stated.prohibited.len(), 2);
    assert_eq!(stated.terms_url, Some(TERMS));
}
