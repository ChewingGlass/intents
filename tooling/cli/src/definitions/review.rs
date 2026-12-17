//! Warnings that ask a reviewer to look before approving a version. They block neither `lint` nor a
//! publish. A `program` recipe trusts each upgrade of its builder, unless the approve authority pins
//! the builder's deployment or an `invokesOnly` postcondition limits the programs that a build calls.
//! A pin is registry state that `lint` cannot read, so the warning names both.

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

    tree.of_kind(Kind::Implementation)
        .filter(|definition| !uncompiled.contains(&definition.path))
        .filter_map(|definition| {
            let unbounded = (!serves_read(&definition.text, &read_ids) && builds_unbounded(&definition.text))
                .then(unbounded_builder);
            let stub = stated(&definition.text, "/message")
                .filter(|message| message.starts_with(STUB_PREFIX))
                .map(|_| stub_message());
            let diagnostics: Vec<Diagnostic> = unbounded.into_iter().chain(stub).collect();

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
    fn the_warning_renders_as_a_warning_and_blocks_nothing() {
        let report = Report { diagnostics: vec![unbounded_builder()], syntax: None };
        let rendered = report.render("builder.json", BUILT);

        assert!(rendered.starts_with("warning[unboundedBuilder]: "));
        assert!(!report.blocks());
    }
}
