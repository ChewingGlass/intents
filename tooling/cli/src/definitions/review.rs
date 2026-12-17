//! Warnings that ask a reviewer to look before approving a version. They block neither `lint` nor a
//! publish. A `program` recipe trusts each upgrade of its builder, unless the approve authority pins
//! the builder's deployment or an `invokesOnly` postcondition limits the programs that a build calls.
//! A pin is registry state that `lint` cannot read, so the warning names both.
//! A static recipe that names a signer input with no signer account fails in a Vector flow.

use std::path::PathBuf;

use serde_json::Value;

use intents_compiler::diagnostic::{Code, Diagnostic, Report};
use intents_compiler::STUB_PREFIX;

use crate::lint::{is_read, serves_read, stated, FileReport};
use crate::tree::{Kind, Tree};

/// A warning for each implementation that compiled, builds a transaction with a `program` recipe,
/// and states no `invokesOnly` postcondition. `uncompiled` names the files that did not compile.
pub fn builder_warnings<'t>(tree: &'t Tree, uncompiled: &[PathBuf]) -> Vec<FileReport<'t>> {
    let read_ids: Vec<String> = tree
        .of_kind(Kind::Interface)
        .filter(|definition| is_read(&definition.text))
        .filter_map(|definition| stated(&definition.text, "/id"))
        .collect();

    let signer_inputs: Vec<InterfaceSigners> = tree.of_kind(Kind::Interface).filter_map(interface_signers).collect();

    tree.of_kind(Kind::Implementation)
        .filter(|definition| !uncompiled.contains(&definition.path))
        .filter_map(|definition| {
            let unbounded = (!serves_read(&definition.text, &read_ids) && builds_unbounded(&definition.text))
                .then(unbounded_builder);
            let stub = stated(&definition.text, "/message")
                .filter(|message| message.starts_with(STUB_PREFIX))
                .map(|_| stub_message());
            let signers = implemented_signers(&definition.text, &signer_inputs);
            let unsigned = unsigned_signer_inputs(&definition.text, signers).into_iter().map(unsigned_signer_input);
            let diagnostics: Vec<Diagnostic> = unbounded.into_iter().chain(stub).chain(unsigned).collect();

            (!diagnostics.is_empty()).then(|| FileReport {
                path: &definition.path,
                text: &definition.text,
                report: Report { diagnostics, syntax: None },
            })
        })
        .collect()
}

/// `plan` and `apply` refuse a stub, so it never reaches the registry.
fn stub_message() -> Diagnostic {
    Diagnostic::new(Code::StubMessage, "/message", "the message is the stub that `intents init` wrote")
        .warning()
        .help("write the message; `plan` and `apply` refuse a stub")
}

/// The signer inputs of one version of an interface.
struct InterfaceSigners {
    id: String,
    names: Vec<String>,
}

fn interface_signers(definition: &crate::tree::Definition) -> Option<InterfaceSigners> {
    let value = serde_json::from_str::<Value>(&definition.text).ok()?;
    let inputs = value.get("inputs").and_then(Value::as_array)?;
    let signs = |input: &&Value| input.get("signer").and_then(Value::as_bool) == Some(true);
    let names = inputs.iter().filter(signs).filter_map(|input| input.get("name")?.as_str().map(str::to_owned));

    Some(InterfaceSigners { id: stated(&definition.text, "/id")?, names: names.collect() })
}

/// The signer inputs of the interface that the implementation names in `implements`, by its id.
fn implemented_signers<'s>(text: &str, interfaces: &'s [InterfaceSigners]) -> &'s [String] {
    let implements = stated(text, "/implements").unwrap_or_default();
    let id = implements.split_once('@').map_or(implements.as_str(), |(id, _)| id);

    interfaces.iter().find(|interface| interface.id == id).map_or(&[], |interface| &interface.names)
}

/// The signer inputs that a static recipe's accounts name, where no account names the input with
/// the signer role. The registry accepts a Vector passthrough's signer role on a readonly entry
/// only when another account of the recipe gives the address that role.
fn unsigned_signer_inputs(text: &str, signer_inputs: &[String]) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    if value.pointer("/recipe/kind").and_then(Value::as_str) != Some("static") {
        return Vec::new();
    }

    let accounts = value.pointer("/recipe/accounts").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let input_of = |account: &Value| {
        let address = account.get("address")?.as_str()?;

        address.strip_prefix("{inputs.")?.strip_suffix('}').map(str::to_owned)
    };
    let signs = |account: &&Value| account.get("signer").and_then(Value::as_bool) == Some(true);
    let signed: Vec<String> = accounts.iter().filter(signs).filter_map(input_of).collect();
    let named: Vec<String> = accounts.iter().filter_map(input_of).collect();

    signer_inputs.iter().filter(|input| named.contains(input) && !signed.contains(input)).cloned().collect()
}

fn unsigned_signer_input(input: String) -> Diagnostic {
    Diagnostic::new(
        Code::UnsignedSignerInput,
        "/recipe/accounts",
        format!("no account gives the signer input `{{inputs.{input}}}` the signer role"),
    )
    .help("state `\"signer\": true` on an account that names it, because a Vector passthrough signs each entry of it")
    .warning()
}

fn builds_unbounded(text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(text) else { return false };
    let builds = value.pointer("/recipe/kind").and_then(Value::as_str) == Some("program");
    let bounded = value
        .get("postConditions")
        .and_then(Value::as_array)
        .is_some_and(|conditions| conditions.iter().any(|condition| condition.get("invokesOnly").is_some()));

    builds && !bounded
}

fn unbounded_builder() -> Diagnostic {
    Diagnostic::new(
        Code::UnboundedBuilder,
        "/recipe/program",
        "an upgrade of this builder can build instructions for any program, because no `invokesOnly` \
         postcondition limits them",
    )
    .help(
        "add an `invokesOnly` postcondition that lists the programs that the builder builds for, or pin the \
         builder's deployment before approving this version",
    )
    .warning()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILT: &str =
        r#"{ "recipe": { "kind": "program", "program": "Sqbdxhm8iPDKepzu9rwNCFLevBeZjB1oSDZhFouLYBr" } }"#;
    const BOUNDED: &str = r#"{ "recipe": { "kind": "program" },
        "postConditions": [{ "invokesOnly": ["TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"] }] }"#;
    const STATIC: &str = r#"{ "recipe": { "kind": "static" } }"#;

    #[test]
    fn only_a_program_recipe_with_no_invokes_only_is_unbounded() {
        assert!(builds_unbounded(BUILT));
        assert!(!builds_unbounded(BOUNDED));
        assert!(!builds_unbounded(STATIC));
    }

    #[test]
    fn a_static_recipe_warns_for_a_signer_input_that_no_account_signs() {
        let recipe = |from: &str| {
            format!(
                r#"{{ "recipe": {{ "kind": "static", "accounts": [
                    {from},
                    {{ "name": "witness", "address": "{{inputs.from}}" }},
                    {{ "name": "to", "address": "{{inputs.to}}", "writable": true }}
                ] }} }}"#
            )
        };
        let signer_inputs = ["from".to_owned()];
        let signed = recipe(r#"{ "name": "from", "address": "{inputs.from}", "signer": true }"#);
        let unsigned = recipe(r#"{ "name": "from", "address": "{inputs.from}", "writable": true }"#);

        assert!(unsigned_signer_inputs(&signed, &signer_inputs).is_empty());
        assert_eq!(unsigned_signer_inputs(&unsigned, &signer_inputs), ["from"]);
        assert!(unsigned_signer_inputs(&unsigned.replace("static", "program"), &signer_inputs).is_empty());
    }

    #[test]
    fn the_warning_renders_as_a_warning_and_blocks_nothing() {
        let report = Report { diagnostics: vec![unbounded_builder()], syntax: None };
        let rendered = report.render("builder.json", BUILT);

        assert!(rendered.starts_with("warning[unboundedBuilder]: "));
        assert!(!report.blocks());
    }
}
