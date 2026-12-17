//! The registry runs a built instruction only when its program is in the implementation's address
//! table (`EXECUTOR_DESIGN.md` 2.2, rule 3). A static or shielded recipe breaks the rule when an
//! instruction's program has no static address, and then fails the lint. A builder or an endpoint
//! breaks it when it builds instructions and states no `invokesOnly`.

use intents_compiler::diagnostic::{Code, Diagnostic, Report};
use intents_compiler::{unnamed_calls, Catalog, IdRange, UnnamedCall};
use intents_spec::{Implementation, RecipeKind, SpecError};

use crate::lint::{stated, FileReport};
use crate::tree::{Definition, Kind, Tree};

/// A finding for each instruction of a static or shielded recipe whose program has no static
/// address.
pub fn unnamed_program_reports<'t>(tree: &'t Tree, catalog: &Catalog) -> Vec<FileReport<'t>> {
    tree.of_kind(Kind::Implementation)
        .filter_map(|definition| {
            let diagnostics = match listed_calls(catalog, definition)? {
                Ok(calls) => calls.into_iter().map(finding).collect(),
                Err(error) => vec![Diagnostic::new(Code::Internal, "/recipe", format!("the compiled bytes: {error}"))],
            };
            let report = Report { diagnostics, syntax: None };

            (!report.is_empty()).then_some(FileReport { path: &definition.path, text: &definition.text, report })
        })
        .collect()
}

/// The unnamed calls of a static or shielded recipe, or `None` for another recipe or a definition
/// that did not compile.
fn listed_calls(catalog: &Catalog, definition: &Definition) -> Option<Result<Vec<UnnamedCall>, SpecError>> {
    let view = match Implementation::parse(compiled(catalog, &definition.text)?) {
        Ok(view) => view,
        Err(error) => return Some(Err(error)),
    };

    match view.recipe() {
        Ok(RecipeKind::Static | RecipeKind::Shielded) => Some(unnamed_calls(&view)),
        Ok(
            RecipeKind::Program
            | RecipeKind::Remote
            | RecipeKind::RemoteTransaction
            | RecipeKind::Read
            | RecipeKind::RemoteOutputs,
        ) => None,
        Err(error) => Some(Err(error)),
    }
}

/// The compiled bytes of the definition, from the catalog.
fn compiled<'c>(catalog: &'c Catalog, text: &str) -> Option<&'c [u8]> {
    let range = IdRange::parse(&format!("{}@{}", stated(text, "/id")?, stated(text, "/version")?)).ok()?;

    catalog.implementation(&range).map(|implementation| implementation.bytes.as_slice())
}

fn finding(call: UnnamedCall) -> Diagnostic {
    let message = match call {
        UnnamedCall::UnfixedProgram { instruction } => {
            format!("the program of instruction {instruction} has no static address")
        }
        UnnamedCall::Unbounded => "the recipe calls programs that nothing bounds".to_owned(),
    };

    Diagnostic::new(Code::UnnamedProgram, "/recipe", message).help(
        "name each program by its address in the instruction, or in an account of the table; the registry \
         refuses any other program",
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use super::*;
    use crate::lint::{compile_tree, is_read, serves_read};

    /// The unnamed calls of a builder or an endpoint.
    fn chosen_calls(catalog: &Catalog, definition: &Definition) -> Vec<UnnamedCall> {
        let Some(implementation) = compiled(catalog, &definition.text) else { return Vec::new() };
        let view = Implementation::parse(implementation).unwrap();
        let chosen =
            matches!(view.recipe().unwrap(), RecipeKind::Program | RecipeKind::Remote | RecipeKind::RemoteTransaction);

        if chosen {
            unnamed_calls(&view).unwrap()
        } else {
            Vec::new()
        }
    }

    fn key(call: UnnamedCall) -> String {
        match call {
            UnnamedCall::UnfixedProgram { .. } => "unfixed".to_owned(),
            UnnamedCall::Unbounded => "unbounded".to_owned(),
        }
    }

    #[test]
    fn every_build_calls_only_named_programs() {
        let tree = Tree::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../definitions")).unwrap();
        let catalog = compile_tree(&tree).catalog;
        let read_ids: Vec<String> = tree
            .of_kind(Kind::Interface)
            .filter(|definition| is_read(&definition.text))
            .filter_map(|definition| stated(&definition.text, "/id"))
            .collect();

        let found: BTreeMap<String, Vec<String>> = tree
            .of_kind(Kind::Implementation)
            .filter(|definition| !serves_read(&definition.text, &read_ids))
            .map(|definition| (stated(&definition.text, "/id").unwrap(), chosen_calls(&catalog, definition)))
            .filter(|(_, calls)| !calls.is_empty())
            .map(|(id, calls)| (id, calls.into_iter().map(key).collect()))
            .collect();

        assert_eq!(found, BTreeMap::new());
    }

    #[test]
    fn a_finding_blocks_the_lint() {
        let report =
            Report { diagnostics: vec![finding(UnnamedCall::UnfixedProgram { instruction: 1 })], syntax: None };

        assert!(report.blocks());
        assert_eq!(report.codes(), [Code::UnnamedProgram]);
    }
}
