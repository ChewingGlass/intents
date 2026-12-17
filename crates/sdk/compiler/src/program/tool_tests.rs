//! `stubs` over the proof-stage fixtures.

use serde_json::json;

use super::stubs;
use super::tests::{catalog, read};
use crate::diagnostic::Code;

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
