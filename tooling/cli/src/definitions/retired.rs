//! `<organization>/retired.json`: the documents that left the organization's tree, which `plan`
//! deprecates where the registry holds them, so that a client offers only their replacements.
//!
//! `{ "interfaces": { "<id>": { "replacedBy": "<id>" } }, "implementations": ["<id>"] }`
//!
//! Both keys are optional, and so is `replacedBy`. Only an interface names a replacement, because
//! the registry takes only a replacement implementation of the same interface. A retired document
//! keeps its versions, so an intent that names it still runs until its publisher removes them.

use serde_json::{Map, Value};

use intents_compiler::diagnostic::{Code, Diagnostic, Report};
use intents_compiler::{Catalog, Id};

use crate::tree::{Kind, RetiredFile};

/// A document that an organization retired, and the interface that replaces it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetiredDocument {
    pub id: Id,
    pub kind: Kind,
    pub replaced_by: Option<Id>,
}

/// The documents that `file` retires, or its findings.
pub fn read_retired(file: &RetiredFile) -> Result<Vec<RetiredDocument>, Report> {
    let object = match serde_json::from_str::<Value>(&file.text) {
        Ok(Value::Object(object)) => object,
        Ok(_) => return Err(report(vec![finding(Code::InvalidJson, "", "the file is a JSON object")])),
        Err(error) => return Err(report(vec![finding(Code::InvalidJson, "", &error.to_string())])),
    };

    let mut findings: Vec<Diagnostic> = object
        .keys()
        .filter(|key| !["interfaces", "implementations"].contains(&key.as_str()))
        .map(|key| finding(Code::UnknownKey, &format!("/{key}"), &format!("unknown key `{key}`")))
        .collect();
    let interfaces = object.get("interfaces").map(|value| interfaces(value, &mut findings)).unwrap_or_default();
    let implementations =
        object.get("implementations").map(|value| implementations(value, &mut findings)).unwrap_or_default();
    findings.extend(foreign(file, interfaces.iter().chain(&implementations)));

    match findings.is_empty() {
        true => Ok(interfaces.into_iter().chain(implementations).collect()),
        false => Err(report(findings)),
    }
}

/// The findings that need the tree: a retired id must be absent from it, and a replacement must be
/// another interface of it.
pub fn check_retired(documents: &[RetiredDocument], catalog: &Catalog) -> Vec<Diagnostic> {
    let held = |id: &Id| {
        catalog.interfaces().any(|interface| interface.id == *id)
            || catalog.implementations().any(|implementation| implementation.id == *id)
            || catalog.circuits().any(|circuit| circuit.id == *id)
    };
    let is_interface = |id: &Id| catalog.interfaces().any(|interface| interface.id == *id);

    let present = documents.iter().filter(|document| held(&document.id)).map(|document| {
        let message = format!("{} is retired, but the tree still holds it. Remove one of them", document.id);

        finding(Code::InvalidValue, &pointer(document), &message)
    });
    let replacements = documents.iter().filter_map(|document| {
        let replacement = document.replaced_by.as_ref().filter(|id| !is_interface(id) || **id == document.id)?;
        let message = format!("{replacement} is not another interface of the tree");

        Some(finding(Code::InvalidValue, &format!("{}/replacedBy", pointer(document)), &message))
    });

    present.chain(replacements).collect()
}

fn interfaces(value: &Value, findings: &mut Vec<Diagnostic>) -> Vec<RetiredDocument> {
    let Some(object) = value.as_object() else {
        findings.push(finding(Code::WrongType, "/interfaces", "`interfaces` maps interface ids to objects"));
        return Vec::new();
    };

    object.iter().filter_map(|(text, settings)| interface(text, settings, findings)).collect()
}

fn interface(text: &str, settings: &Value, findings: &mut Vec<Diagnostic>) -> Option<RetiredDocument> {
    let at = format!("/interfaces/{text}");
    let id = Id::parse(text).map_err(|reason| findings.push(finding(Code::InvalidValue, &at, &reason))).ok()?;
    let empty = Map::new();
    let object = settings.as_object().unwrap_or_else(|| {
        findings.push(finding(Code::WrongType, &at, "a retired interface is an object"));
        &empty
    });
    findings.extend(
        object
            .keys()
            .filter(|key| key.as_str() != "replacedBy")
            .map(|key| finding(Code::UnknownKey, &format!("{at}/{key}"), &format!("unknown key `{key}`"))),
    );

    let replaced_by = object.get("replacedBy").and_then(|value| {
        let parsed = value.as_str().ok_or_else(|| "`replacedBy` is an id".to_owned()).and_then(Id::parse);

        parsed.map_err(|reason| findings.push(finding(Code::InvalidValue, &format!("{at}/replacedBy"), &reason))).ok()
    });

    Some(RetiredDocument { id, kind: Kind::Interface, replaced_by })
}

fn implementations(value: &Value, findings: &mut Vec<Diagnostic>) -> Vec<RetiredDocument> {
    let Some(list) = value.as_array() else {
        findings.push(finding(Code::WrongType, "/implementations", "`implementations` is a list of ids"));
        return Vec::new();
    };

    list.iter()
        .enumerate()
        .filter_map(|(position, value)| {
            let at = format!("/implementations/{position}");
            let parsed =
                value.as_str().ok_or_else(|| "a retired implementation is an id".to_owned()).and_then(Id::parse);
            let id = parsed.map_err(|reason| findings.push(finding(Code::InvalidValue, &at, &reason))).ok()?;

            Some(RetiredDocument { id, kind: Kind::Implementation, replaced_by: None })
        })
        .collect()
}

/// An organization retires only its own documents, because only its authority can deprecate them.
fn foreign<'d>(file: &'d RetiredFile, documents: impl Iterator<Item = &'d RetiredDocument>) -> Vec<Diagnostic> {
    documents
        .filter(|document| document.id.organization != file.organization)
        .map(|document| {
            let message = format!("{} is not a document of {}", document.id, file.organization);

            finding(Code::InvalidValue, &pointer(document), &message)
        })
        .collect()
}

fn pointer(document: &RetiredDocument) -> String {
    match document.kind {
        Kind::Interface => format!("/interfaces/{}", document.id),
        Kind::Implementation | Kind::Circuit => format!("/implementations/{}", document.id),
    }
}

fn finding(code: Code, pointer: &str, message: &str) -> Diagnostic {
    Diagnostic::new(code, pointer, message)
}

fn report(diagnostics: Vec<Diagnostic>) -> Report {
    Report { diagnostics, syntax: None }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::lint::compile_tree;
    use crate::tree::Tree;

    fn file(text: &str) -> RetiredFile {
        RetiredFile { path: PathBuf::from("retired.json"), organization: "chewing.glass".into(), text: text.into() }
    }

    fn id(text: &str) -> Id {
        Id::parse(text).unwrap()
    }

    #[test]
    fn reads_the_retired_interfaces_and_implementations() {
        let text = r#"{ "interfaces": { "chewing.glass/token.transfer": { "replacedBy": "solana.org/token.transfer" } },
                       "implementations": ["chewing.glass/splToken.transfer"] }"#;

        assert_eq!(
            read_retired(&file(text)).ok(),
            Some(vec![
                RetiredDocument {
                    id: id("chewing.glass/token.transfer"),
                    kind: Kind::Interface,
                    replaced_by: Some(id("solana.org/token.transfer")),
                },
                RetiredDocument {
                    id: id("chewing.glass/splToken.transfer"),
                    kind: Kind::Implementation,
                    replaced_by: None
                },
            ])
        );
    }

    #[test]
    fn refuses_another_organization_an_unknown_key_and_a_replacement_of_an_implementation() {
        let codes = |text: &str| read_retired(&file(text)).err().map(|report| report.codes());

        assert_eq!(codes(r#"{ "implementations": ["solana.org/splToken.transfer"] }"#), Some(vec![Code::InvalidValue]));
        assert_eq!(codes(r#"{ "removed": [] }"#), Some(vec![Code::UnknownKey]));
        assert_eq!(codes(r#"{ "implementations": [{ "replacedBy": "a.b/c" }] }"#), Some(vec![Code::InvalidValue]));
        assert_eq!(
            codes(r#"{ "interfaces": { "chewing.glass/a": { "endOfLife": "2027-01-01" } } }"#),
            Some(vec![Code::UnknownKey])
        );
    }

    /// A retired id must be gone from the tree, and its replacement must be an interface there.
    #[test]
    fn refuses_a_retired_id_that_the_tree_holds_and_a_replacement_that_it_lacks() {
        let tree = Tree::read(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../definitions")).unwrap();
        let catalog = compile_tree(&tree).catalog;
        let retired = |name: &str, replacement: &str| RetiredDocument {
            id: id(name),
            kind: Kind::Interface,
            replaced_by: Some(id(replacement)),
        };
        let messages = |document: RetiredDocument| {
            check_retired(&[document], &catalog).into_iter().map(|finding| finding.message).collect::<Vec<_>>()
        };

        assert_eq!(
            messages(retired("chewing.glass/token.transfer", "solana.org/token.transfer")),
            Vec::<String>::new()
        );
        assert_eq!(
            messages(retired("chewing.glass/token.launch", "solana.org/token.transfer")),
            ["chewing.glass/token.launch is retired, but the tree still holds it. Remove one of them"]
        );
        assert_eq!(
            messages(retired("chewing.glass/token.transfer", "solana.org/splToken.transfer")),
            ["solana.org/splToken.transfer is not another interface of the tree"]
        );
    }
}
