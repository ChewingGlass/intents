//! `shrink` and `stubs` over the proof-stage fixtures.

use serde_json::{json, Value};

use super::tests::{catalog, read};
use super::{
    planned_instructions, resolve_program, shrink, shrink_composition, stubs, CompositionTarget, IdlTexts, ProgramText,
    ShrinkTarget,
};
use crate::diagnostic::Code;

fn shrunk(document: &str, idl: &str, program_name: &str) -> Value {
    let document: Value =
        serde_json::from_str(&read(&format!("definitions/chewing.glass/implementations/{document}"))).unwrap();
    let idl = read(&format!("fixtures/idl/{idl}.json"));
    let target = ShrinkTarget { idl: &idl, organization: "chewing.glass", program_name };
    let shrunk = shrink(&document, &target, &catalog()).unwrap();
    let program = json!({
        "organization": "chewing.glass",
        "programName": program_name,
        "cluster": document["cluster"],
        "instructions": { shrunk.instruction: shrunk.entry },
    });
    let text = program.to_string();
    let resolved =
        resolve_program(ProgramText { text: &text, path: None }, &IdlTexts::main(Some(&idl)), &catalog()).unwrap();

    assert_eq!(
        planned_instructions(&resolved.last().unwrap().value, &catalog()),
        planned_instructions(&document, &catalog())
    );
    shrunk.entry
}

#[test]
fn each_fixture_document_shrinks_to_an_entry_that_plans_the_same_instructions() {
    let system = shrunk("system/token/transfer.json", "system", "system");
    shrunk("vector/account/close.json", "vector", "vector");
    shrunk("vector/account/closeNonce.json", "vector", "vector");
    shrunk("intents/registry/setDefinitionPauseAuthority.json", "registry", "intents.registry");
    shrunk("intents/registry/setAdmin.json", "registry", "intents.registry");
    shrunk("pumpFun/curve/swap/sell.json", "pump", "pumpFun");

    assert_eq!(
        system["inputs"],
        json!({ "from": "accounts.source", "to": "accounts.destination", "amount": "data.amount" })
    );
    assert!(system.get("accounts").is_none() && system.get("data").is_none());
}

/// Every instruction of each fixture IDL compiles with its stub, or gives a refusal with a remedy.
#[test]
fn each_stub_compiles_or_names_a_remedy() {
    for name in ["system", "vector", "registry", "pump"] {
        let idl = read(&format!("fixtures/idl/{name}.json"));
        let generated = stubs(&idl).unwrap();

        for stub in generated.stubs {
            let program = json!({
                "organization": "chewing.glass",
                "programName": name,
                "cluster": "mainnet",
                "instructions": { &stub.instruction: stub.entry },
            });

            if let Err(report) = catalog().compile_program(&program.to_string(), Some(&idl)) {
                let unexplained: Vec<_> = report
                    .diagnostics
                    .iter()
                    .filter(|diagnostic| diagnostic.remedy.is_none() && diagnostic.code != Code::NoStaticForm)
                    .map(|diagnostic| (diagnostic.code, diagnostic.message.clone()))
                    .collect();
                assert!(unexplained.is_empty(), "{name}.{}: {unexplained:?}", stub.instruction);
            }
        }
    }
}

#[test]
fn a_token_transfer_shrinks_to_a_composition_of_two_idl_instructions() {
    let document: Value =
        serde_json::from_str(&read("definitions/chewing.glass/implementations/splToken/transfer.json")).unwrap();
    let programs = "definitions/chewing.glass/programs";
    let idls = IdlTexts {
        main: Some(read(&format!("{programs}/splToken/tree.json"))),
        named: [("associatedToken".to_owned(), read(&format!("{programs}/associatedToken/tree.json")))].into(),
    };
    let target = CompositionTarget { idls: &idls, organization: "chewing.glass", program_name: "splToken" };

    let entry = shrink_composition(&document, &target, &catalog()).unwrap();

    let names: Vec<&Value> = entry["instructions"].as_array().unwrap().iter().map(|call| &call["name"]).collect();
    assert_eq!(names, [&json!("createIdempotent"), &json!("transferChecked")]);
    assert_eq!(entry["inputs"]["from"], "instructions.transferChecked.accounts.authority");
}
